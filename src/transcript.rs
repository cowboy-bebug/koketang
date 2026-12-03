use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Prompt(String),
    Reply(String),
    Tool(String),
    Divider,
}

use serde_json::Value;

use crate::format::truncate;
use crate::status::valid_id;

const TOOL_ARG: usize = 80;

pub fn claude_dir(home: &Path) -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"))
}

fn prompt(content: &Value) -> Option<String> {
    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => {
            if blocks.iter().any(|b| b["type"] == "tool_result") {
                return None;
            }
            blocks
                .iter()
                .filter_map(|b| match b["type"].as_str()? {
                    "text" => b["text"].as_str().map(String::from),
                    "image" => Some("[image]".into()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
        _ => return None,
    };
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("<command-name>") {
        return rest.split("</command-name>").next().map(String::from);
    }
    (!text.is_empty() && !text.starts_with('<')).then(|| text.to_string())
}

fn tool(block: &Value) -> Option<String> {
    let name = block["name"].as_str()?;
    let input = &block["input"];
    let arg = [
        "command",
        "file_path",
        "pattern",
        "url",
        "query",
        "description",
        "prompt",
    ]
    .iter()
    .find_map(|k| input[*k].as_str())
    .unwrap_or("");
    let first = arg.lines().next().unwrap_or("").trim();
    Some(format!("{name}({})", truncate(first, TOOL_ARG)))
}

pub fn parse(text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Ok(d) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if d["isSidechain"] == true || d["isMeta"] == true || d["isCompactSummary"] == true {
            continue;
        }
        let content = &d["message"]["content"];
        match d["type"].as_str() {
            Some("user") => out.extend(prompt(content).map(Entry::Prompt)),
            Some("assistant") => {
                for b in content.as_array().into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") => {
                            let t = b["text"].as_str().unwrap_or("").trim();
                            if !t.is_empty() {
                                out.push(Entry::Reply(t.to_string()));
                            }
                        }
                        Some("tool_use") => out.extend(tool(b).map(Entry::Tool)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn find(claude_dir: &Path, conversation: &str) -> Option<PathBuf> {
    if !valid_id(conversation) {
        return None;
    }
    let name = format!("{conversation}.jsonl");
    std::fs::read_dir(claude_dir.join("projects"))
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path().join(&name))
        .find(|p| p.is_file())
}

pub fn load(claude_dir: &Path, conversations: &[String]) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    let mut found = false;
    for c in conversations {
        let Some(text) = find(claude_dir, c).and_then(|p| std::fs::read_to_string(p).ok()) else {
            continue;
        };
        if found {
            out.push(Entry::Divider);
        }
        found = true;
        out.extend(parse(&text));
    }
    if found {
        Ok(out)
    } else {
        Err("no transcript found for this session".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"type":"mode","mode":"normal","sessionId":"a"}
{"type":"user","message":{"role":"user","content":"what is this permission group?"}}
{"type":"user","isMeta":true,"message":{"role":"user","content":[{"type":"text","text":"Caveat: internal"}]}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"hmm"}]}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Bash","input":{"command":"grep -rn permissiongroup framework/\necho done","description":"find it"}}]}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":"lots of output"}]}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Read","input":{"file_path":"/r/framework/User.php"}}]}}
{"type":"assistant","isSidechain":true,"message":{"role":"assistant","content":[{"type":"text","text":"subagent chatter"}]}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"A permission group is a role."}]}}
{"type":"user","message":{"role":"user","content":"<command-name>/compact</command-name>\n<command-message>compact</command-message>"}}
{"type":"user","message":{"role":"user","content":"<local-command-stdout>Compacted</local-command-stdout>"}}
{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"This session is being continued"}}
{"type":"user","message":{"role":"user","content":[{"type":"image","source":{}},{"type":"text","text":"look at this"}]}}
not json at all
"#;

    #[test]
    fn parse_keeps_prompts_replies_and_one_line_per_tool() {
        assert_eq!(
            parse(SAMPLE),
            [
                Entry::Prompt("what is this permission group?".into()),
                Entry::Tool("Bash(grep -rn permissiongroup framework/)".into()),
                Entry::Tool("Read(/r/framework/User.php)".into()),
                Entry::Reply("A permission group is a role.".into()),
                Entry::Prompt("/compact".into()),
                Entry::Prompt("[image] look at this".into()),
            ]
        );
    }

    #[test]
    fn long_tool_arguments_are_cut() {
        let long = format!(
            r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"Bash","input":{{"command":"{}"}}}}]}}}}"#,
            "x".repeat(200)
        );
        let Entry::Tool(t) = &parse(&long)[0] else {
            panic!()
        };
        assert!(t.chars().count() <= 90, "{t}");
        assert!(t.ends_with("…)"), "{t}");
    }

    #[test]
    fn load_joins_conversations_with_a_divider_and_skips_missing_ones() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("projects").join("-r-org");
        std::fs::create_dir_all(&dir).unwrap();
        let one = r#"{"type":"user","message":{"content":"first"}}"#;
        let two = r#"{"type":"user","message":{"content":"second"}}"#;
        std::fs::write(dir.join("c1.jsonl"), one).unwrap();
        std::fs::write(dir.join("c2.jsonl"), two).unwrap();
        assert_eq!(find(d.path(), "c2"), Some(dir.join("c2.jsonl")));
        assert_eq!(find(d.path(), "../c2"), None);
        let ids = ["c1", "gone", "c2"].map(String::from);
        assert_eq!(
            load(d.path(), &ids).unwrap(),
            [
                Entry::Prompt("first".into()),
                Entry::Divider,
                Entry::Prompt("second".into()),
            ]
        );
        assert!(load(d.path(), &["gone".to_string()]).is_err());
        assert!(load(d.path(), &[]).is_err());
    }
}
