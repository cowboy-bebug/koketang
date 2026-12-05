use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::format::truncate;

#[derive(Deserialize, Debug, Clone)]
pub struct HookInput {
    pub session_id: String,
    pub hook_event_name: String,
    pub tool_name: Option<String>,
    pub tool_input: Option<Value>,
    pub notification_type: Option<String>,
    pub message: Option<String>,
    pub last_assistant_message: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Activity {
    Running,
    Waiting,
    Idle,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Status {
    pub activity: Activity,
    pub at: i64,
    pub detail: Option<String>,
    pub pending_tool: Option<String>,
    pub last_message: Option<String>,
    pub prompted: bool,
    #[serde(default)]
    pub resume_id: Option<String>,
    #[serde(default)]
    pub conversations: Vec<String>,
}

pub fn apply(prev: Option<&Status>, input: &HookInput, now: i64) -> Option<Status> {
    let mut s = prev.cloned().unwrap_or(Status {
        activity: Activity::Idle,
        at: now,
        detail: None,
        pending_tool: None,
        last_message: None,
        prompted: false,
        resume_id: None,
        conversations: vec![],
    });
    s.at = now;
    let tool = input.tool_name.as_deref().unwrap_or("");
    match input.hook_event_name.as_str() {
        "SessionStart" => {
            s.activity = Activity::Idle;
            s.detail = None;
            s.pending_tool = None;
        }
        "UserPromptSubmit" => {
            s.activity = Activity::Running;
            s.prompted = true;
            s.resume_id = Some(input.session_id.clone());
            if s.conversations.last() != Some(&input.session_id) {
                s.conversations.push(input.session_id.clone());
            }
            s.detail = None;
            s.pending_tool = None;
        }
        "PreToolUse" if tool == "AskUserQuestion" => {
            s.activity = Activity::Waiting;
            s.detail = Some(
                input
                    .tool_input
                    .as_ref()
                    .and_then(|v| {
                        v.get("questions")?
                            .as_array()?
                            .first()?
                            .get("question")?
                            .as_str()
                    })
                    .map(String::from)
                    .unwrap_or_else(|| "has a question".into()),
            );
        }
        "PreToolUse" if tool == "ExitPlanMode" => {
            s.activity = Activity::Waiting;
            s.detail = Some("plan ready for review".into());
        }
        "PreToolUse" => {
            let summary = summarize_tool(tool, input.tool_input.as_ref());
            s.activity = Activity::Running;
            s.detail = Some(summary.clone());
            s.pending_tool = Some(summary);
        }
        "PostToolUse" => {
            s.activity = Activity::Running;
            s.detail = None;
            s.pending_tool = None;
        }
        "Notification" if input.notification_type.as_deref() == Some("permission_prompt") => {
            if s.activity == Activity::Waiting && s.detail.is_some() {
                return Some(s);
            }
            s.activity = Activity::Waiting;
            s.detail = match &s.pending_tool {
                Some(t) => Some(format!("needs permission: {t}")),
                None => input.message.clone(),
            };
        }
        "Notification"
            if input.notification_type.as_deref() == Some("idle_prompt")
                && s.activity == Activity::Running =>
        {
            s.activity = Activity::Idle;
            s.detail = None;
            s.pending_tool = None;
        }
        "Stop" => {
            s.activity = Activity::Idle;
            s.detail = None;
            s.pending_tool = None;
            if let Some(line) = input
                .last_assistant_message
                .as_deref()
                .and_then(|m| m.lines().map(str::trim).find(|l| !l.is_empty()))
            {
                s.last_message = Some(line.to_string());
            }
        }
        _ => return None,
    }
    Some(s)
}

pub fn summarize_tool(name: &str, input: Option<&Value>) -> String {
    let field = |k: &str| input.and_then(|v| v.get(k)?.as_str());
    match name {
        "Bash" => match field("command").and_then(|c| c.lines().next()) {
            Some(line) => format!("Bash({})", truncate(line.trim(), 40)),
            None => name.to_string(),
        },
        "Edit" | "Write" | "Read" | "NotebookEdit" => {
            let file = field("file_path")
                .or_else(|| field("notebook_path"))
                .and_then(|p| Path::new(p).file_name()?.to_str());
            match file {
                Some(f) => format!("{name} {f}"),
                None => name.to_string(),
            }
        }
        "Grep" | "Glob" => match field("pattern") {
            Some(p) => format!("{name} {}", truncate(p, 40)),
            None => name.to_string(),
        },
        _ => name.to_string(),
    }
}

pub fn last_line(paused: bool, status: Option<&Status>) -> String {
    if paused {
        return "paused".into();
    }
    let Some(s) = status else {
        return String::new();
    };
    if s.activity != Activity::Idle
        && let Some(d) = &s.detail
    {
        return d.clone();
    }
    s.last_message.clone().unwrap_or_default()
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn read(dir: &Path, id: &str) -> Option<Status> {
    if !valid_id(id) {
        return None;
    }
    let text = std::fs::read_to_string(dir.join(format!("{id}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write(dir: &Path, id: &str, s: &Status) -> Result<()> {
    if !valid_id(id) {
        anyhow::bail!("invalid session id");
    }
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{id}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(s)?)?;
    std::fs::rename(&tmp, dir.join(format!("{id}.json")))?;
    Ok(())
}

pub fn run_hook(
    dir: &Path,
    stdin: &str,
    now: i64,
    id_override: Option<&str>,
) -> Option<(String, Option<Activity>, Activity)> {
    let input = serde_json::from_str::<HookInput>(stdin).ok()?;
    let id = id_override.unwrap_or(&input.session_id);
    if !valid_id(id) {
        return None;
    }
    let prev = read(dir, id);
    let next = apply(prev.as_ref(), &input, now)?;
    write(dir, id, &next).ok()?;
    Some((id.to_string(), prev.map(|p| p.activity), next.activity))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(json: &str) -> HookInput {
        serde_json::from_str(json).unwrap()
    }

    fn status(activity: Activity) -> Status {
        Status {
            activity,
            at: 1,
            detail: Some("old detail".into()),
            pending_tool: Some("Bash(ls)".into()),
            last_message: Some("earlier".into()),
            prompted: true,
            resume_id: None,
            conversations: vec![],
        }
    }

    #[test]
    fn session_start_is_idle_and_keeps_history() {
        let prev = status(Activity::Running);
        let s = apply(
            Some(&prev),
            &input(r#"{"session_id":"s","hook_event_name":"SessionStart","source":"resume"}"#),
            9,
        )
        .unwrap();
        assert_eq!(s.activity, Activity::Idle);
        assert_eq!(s.at, 9);
        assert_eq!(s.detail, None);
        assert_eq!(s.last_message.as_deref(), Some("earlier"));
        assert!(s.prompted);
    }

    #[test]
    fn fresh_session_start_has_no_prompt() {
        let s = apply(
            None,
            &input(r#"{"session_id":"s","hook_event_name":"SessionStart","source":"startup"}"#),
            1,
        )
        .unwrap();
        assert_eq!(s.activity, Activity::Idle);
        assert!(!s.prompted);
        assert_eq!(s.last_message, None);
    }

    #[test]
    fn prompt_submit_is_running_and_prompted() {
        let mut prev = status(Activity::Idle);
        prev.prompted = false;
        let s = apply(
            Some(&prev),
            &input(r#"{"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"hi"}"#),
            2,
        )
        .unwrap();
        assert_eq!(s.activity, Activity::Running);
        assert!(s.prompted);
        assert_eq!(s.detail, None);
    }

    #[test]
    fn ask_user_question_waits_with_question() {
        let s = apply(
			None,
			&input(
				r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Should I open a PR against main?","options":[]}]}}"#,
			),
			1,
		)
		.unwrap();
        assert_eq!(s.activity, Activity::Waiting);
        assert_eq!(
            s.detail.as_deref(),
            Some("Should I open a PR against main?")
        );
    }

    #[test]
    fn ask_user_question_without_text() {
        let s = apply(
			None,
			&input(r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":{}}"#),
			1,
		)
		.unwrap();
        assert_eq!(s.detail.as_deref(), Some("has a question"));
    }

    #[test]
    fn exit_plan_mode_waits() {
        let s = apply(
			None,
			&input(r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"ExitPlanMode","tool_input":{"plan":"x"}}"#),
			1,
		)
		.unwrap();
        assert_eq!(s.activity, Activity::Waiting);
        assert_eq!(s.detail.as_deref(), Some("plan ready for review"));
    }

    #[test]
    fn other_tool_runs_with_summary() {
        let s = apply(
			None,
			&input(
				r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"pnpm test --filter consultation-mfe\necho done"}}"#,
			),
			1,
		)
		.unwrap();
        assert_eq!(s.activity, Activity::Running);
        assert_eq!(
            s.detail.as_deref(),
            Some("Bash(pnpm test --filter consultation-mfe)")
        );
        assert_eq!(s.pending_tool, s.detail);
    }

    #[test]
    fn post_tool_use_runs_and_clears() {
        let s = apply(
            Some(&status(Activity::Waiting)),
            &input(r#"{"session_id":"s","hook_event_name":"PostToolUse","tool_name":"Bash"}"#),
            1,
        )
        .unwrap();
        assert_eq!(s.activity, Activity::Running);
        assert_eq!(s.detail, None);
        assert_eq!(s.pending_tool, None);
    }

    #[test]
    fn permission_names_pending_tool() {
        let pre = apply(
			None,
			&input(
				r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"file_path":"/x/written.txt","content":"x"}}"#,
			),
			1,
		)
		.unwrap();
        let s = apply(
			Some(&pre),
			&input(
				r#"{"session_id":"s","hook_event_name":"Notification","message":"Claude needs your permission","notification_type":"permission_prompt"}"#,
			),
			2,
		)
		.unwrap();
        assert_eq!(s.activity, Activity::Waiting);
        assert_eq!(
            s.detail.as_deref(),
            Some("needs permission: Write written.txt")
        );
    }

    #[test]
    fn permission_after_question_keeps_question() {
        let pre = apply(
			None,
			&input(
				r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"hi or bye?"}]}}"#,
			),
			1,
		)
		.unwrap();
        let s = apply(
			Some(&pre),
			&input(
				r#"{"session_id":"s","hook_event_name":"Notification","message":"Claude needs your permission","notification_type":"permission_prompt"}"#,
			),
			2,
		)
		.unwrap();
        assert_eq!(s.activity, Activity::Waiting);
        assert_eq!(s.detail.as_deref(), Some("hi or bye?"));
    }

    #[test]
    fn permission_without_pending_tool_uses_message() {
        let s = apply(
			None,
			&input(
				r#"{"session_id":"s","hook_event_name":"Notification","message":"Claude needs your permission","notification_type":"permission_prompt"}"#,
			),
			2,
		)
		.unwrap();
        assert_eq!(s.detail.as_deref(), Some("Claude needs your permission"));
    }

    #[test]
    fn idle_prompt_changes_nothing() {
        let prev = status(Activity::Idle);
        assert_eq!(
            apply(
                Some(&prev),
                &input(
                    r#"{"session_id":"s","hook_event_name":"Notification","message":"Claude is waiting for your input","notification_type":"idle_prompt"}"#
                ),
                5
            ),
            None
        );
    }

    #[test]
    fn idle_prompt_settles_a_stuck_running_session() {
        let idle = r#"{"session_id":"s","hook_event_name":"Notification","message":"Claude is waiting for your input","notification_type":"idle_prompt"}"#;
        let s = apply(Some(&status(Activity::Running)), &input(idle), 5).unwrap();
        assert_eq!(s.activity, Activity::Idle);
        assert_eq!(s.detail, None);
        assert_eq!(s.pending_tool, None);
        assert_eq!(s.last_message.as_deref(), Some("earlier"));
        assert_eq!(
            apply(Some(&status(Activity::Waiting)), &input(idle), 5),
            None
        );
    }

    #[test]
    fn stop_takes_first_line() {
        let s = apply(
			Some(&status(Activity::Running)),
			&input(
				r#"{"session_id":"s","hook_event_name":"Stop","last_assistant_message":"\n\nDone.\nMore"}"#,
			),
			3,
		)
		.unwrap();
        assert_eq!(s.activity, Activity::Idle);
        assert_eq!(s.last_message.as_deref(), Some("Done."));
        assert_eq!(s.detail, None);
        assert_eq!(s.pending_tool, None);
    }

    #[test]
    fn unknown_event_changes_nothing() {
        assert_eq!(
            apply(
                None,
                &input(r#"{"session_id":"s","hook_event_name":"PreCompact"}"#),
                1
            ),
            None
        );
    }

    #[test]
    fn summaries() {
        let v = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        assert_eq!(
            summarize_tool(
                "Edit",
                Some(&v(r#"{"file_path":"/a/src/ReferralSummary.tsx"}"#))
            ),
            "Edit ReferralSummary.tsx"
        );
        assert_eq!(
            summarize_tool("Grep", Some(&v(r#"{"pattern":"vetPartner"}"#))),
            "Grep vetPartner"
        );
        assert_eq!(
            summarize_tool("Glob", Some(&v(r#"{"pattern":"**/*.rs"}"#))),
            "Glob **/*.rs"
        );
        assert_eq!(summarize_tool("WebFetch", None), "WebFetch");
        assert_eq!(summarize_tool("Bash", None), "Bash");
        let long = format!(r#"{{"command":"{}"}}"#, "x".repeat(60));
        assert_eq!(
            summarize_tool("Bash", Some(&v(&long))),
            format!("Bash({}…)", "x".repeat(39))
        );
    }

    #[test]
    fn last_line_precedence() {
        let mut s = status(Activity::Waiting);
        s.detail = Some("needs permission: Edit a.rs".into());
        assert_eq!(last_line(true, Some(&s)), "paused");
        assert_eq!(last_line(false, Some(&s)), "needs permission: Edit a.rs");
        s.activity = Activity::Running;
        s.detail = Some("Bash(ls)".into());
        assert_eq!(last_line(false, Some(&s)), "Bash(ls)");
        s.detail = None;
        assert_eq!(last_line(false, Some(&s)), "earlier");
        s.activity = Activity::Idle;
        s.detail = Some("stale".into());
        assert_eq!(last_line(false, Some(&s)), "earlier");
        assert_eq!(last_line(false, None), "");
    }

    #[test]
    fn prompt_records_resume_id_and_clear_keeps_it() {
        let s = apply(
            None,
            &input(r#"{"session_id":"orig","hook_event_name":"UserPromptSubmit","prompt":"hi"}"#),
            1,
        )
        .unwrap();
        assert_eq!(s.resume_id.as_deref(), Some("orig"));
        let s = apply(
            Some(&s),
            &input(r#"{"session_id":"fresh","hook_event_name":"SessionStart","source":"clear"}"#),
            2,
        )
        .unwrap();
        assert_eq!(s.resume_id.as_deref(), Some("orig"));
        let s = apply(
            Some(&s),
            &input(
                r#"{"session_id":"fresh","hook_event_name":"UserPromptSubmit","prompt":"again"}"#,
            ),
            3,
        )
        .unwrap();
        assert_eq!(s.resume_id.as_deref(), Some("fresh"));
        assert_eq!(s.conversations, ["orig", "fresh"]);
        let s = apply(
            Some(&s),
            &input(
                r#"{"session_id":"fresh","hook_event_name":"UserPromptSubmit","prompt":"more"}"#,
            ),
            4,
        )
        .unwrap();
        assert_eq!(s.conversations, ["orig", "fresh"]);
        let old: Status = serde_json::from_str(
            r#"{"activity":"Idle","at":1,"detail":null,"pending_tool":null,"last_message":null,"prompted":true,"resume_id":"x"}"#,
        )
        .unwrap();
        assert!(old.conversations.is_empty());
    }

    #[test]
    fn hook_prefers_koketang_id_over_claude_id() {
        let dir = tempfile::tempdir().unwrap();
        run_hook(
            dir.path(),
            r#"{"session_id":"after-clear","hook_event_name":"Stop","last_assistant_message":"hi"}"#,
            7,
            Some("1a2b3c4d-0000-4000-8000-000000000000"),
        );
        assert!(read(dir.path(), "1a2b3c4d-0000-4000-8000-000000000000").is_some());
        assert!(read(dir.path(), "after-clear").is_none());
        run_hook(
            dir.path(),
            r#"{"session_id":"x","hook_event_name":"Stop"}"#,
            7,
            Some("../bad"),
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn hook_ignores_garbage() {
        let dir = tempfile::tempdir().unwrap();
        run_hook(dir.path(), "not json", 0, None);
        run_hook(
            dir.path(),
            r#"{"session_id":"../evil","hook_event_name":"Stop"}"#,
            0,
            None,
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        std::fs::write(dir.path().join("t.json"), r#"{"activity":"#).unwrap();
        assert_eq!(read(dir.path(), "t"), None);
    }

    #[test]
    fn hook_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let status_dir = dir.path().join("status");
        run_hook(
            &status_dir,
            r#"{"session_id":"s","hook_event_name":"Stop","last_assistant_message":"hi"}"#,
            7,
            None,
        );
        let s = read(&status_dir, "s").unwrap();
        assert_eq!(s.activity, Activity::Idle);
        assert_eq!(s.last_message.as_deref(), Some("hi"));
        assert_eq!(std::fs::read_dir(&status_dir).unwrap().count(), 1);
    }
}
