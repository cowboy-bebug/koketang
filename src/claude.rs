use std::path::Path;

use anyhow::{Context, Result};
use uuid::Uuid;

use crate::status::Status;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    Fresh,
    Resume(String),
}

pub fn launch_kind(status: Option<&Status>, id: &Uuid) -> Launch {
    match status {
        Some(s) if s.prompted => {
            Launch::Resume(s.resume_id.clone().unwrap_or_else(|| id.to_string()))
        }
        _ => Launch::Fresh,
    }
}

fn quote(s: &str) -> String {
    shlex::try_quote(s)
        .map(|q| q.into_owned())
        .unwrap_or_else(|_| format!("'{}'", s.replace('\0', "").replace('\'', "'\"'\"'")))
}

pub fn claude_command(
    program: &str,
    launch: Launch,
    id: &Uuid,
    name: &str,
    settings: &Path,
    prompt: Option<&str>,
) -> String {
    let (flag, target, prompt) = match launch {
        Launch::Fresh => ("--session-id", id.to_string(), prompt),
        Launch::Resume(rid) => ("--resume", rid, None),
    };
    let mut cmd = format!(
        "{} {flag} {} --name {} --settings {}",
        quote(program),
        quote(&target),
        quote(name),
        quote(&settings.to_string_lossy())
    );
    if let Some(p) = prompt.filter(|p| !p.trim().is_empty()) {
        cmd.push_str(&format!(" -- {}", quote(p)));
    }
    cmd
}

pub fn pane_command(
    id: &Uuid,
    status_dir: &Path,
    setup: Option<&str>,
    claude: &str,
    metrics: bool,
) -> String {
    let env = format!(
        "export KOKETANG_ID={id} KOKETANG_STATUS_DIR={} KOKETANG_RUN=$${}; ",
        quote(&status_dir.to_string_lossy()),
        if metrics { "" } else { " KOKETANG_METRICS=0" }
    );
    match setup {
        None => format!("{env}exec {claude}"),
        Some(setup) => format!(
            "{env}{setup} && exec {claude} || {{ echo; echo 'koketang: setup failed'; exec \"${{SHELL:-sh}}\"; }}"
        ),
    }
}

pub fn write_hook_settings(path: &Path, exe: &Path) -> Result<()> {
    let command = format!("{} hook", quote(&exe.to_string_lossy()));
    let entry = |matcher: bool| {
        let hooks = serde_json::json!([{ "type": "command", "command": command }]);
        if matcher {
            serde_json::json!([{ "matcher": "*", "hooks": hooks }])
        } else {
            serde_json::json!([{ "hooks": hooks }])
        }
    };
    let settings = serde_json::json!({
        "statusLine": {
            "type": "command",
            "command": format!("{} statusline", quote(&exe.to_string_lossy())),
        },
        "hooks": {
            "SessionStart": entry(false),
            "UserPromptSubmit": entry(false),
            "PreToolUse": entry(true),
            "PostToolUse": entry(true),
            "Notification": entry(false),
            "Stop": entry(false),
        }
    });
    std::fs::write(path, serde_json::to_vec_pretty(&settings)?)
        .with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Activity;

    fn id() -> Uuid {
        Uuid::parse_str("1a2b3c4d-0000-4000-8000-000000000000").unwrap()
    }

    #[test]
    fn fresh_command() {
        let cmd = claude_command(
            "claude",
            Launch::Fresh,
            &id(),
            "it's $HOME",
            Path::new("/s/claude settings.json"),
            None,
        );
        assert_eq!(
            cmd,
            "claude --session-id 1a2b3c4d-0000-4000-8000-000000000000 --name \"it's \"'$HOME' --settings '/s/claude settings.json'"
        );
        let parts = shlex::split(&cmd).unwrap();
        assert_eq!(parts[4], "it's $HOME");
    }

    #[test]
    fn resume_command() {
        let cmd = claude_command(
            "/opt/my claude",
            Launch::Resume(id().to_string()),
            &id(),
            "vet partner",
            Path::new("/s/h.json"),
            Some("ignored on resume"),
        );
        assert_eq!(
            shlex::split(&cmd).unwrap(),
            [
                "/opt/my claude",
                "--resume",
                "1a2b3c4d-0000-4000-8000-000000000000",
                "--name",
                "vet partner",
                "--settings",
                "/s/h.json"
            ]
        );
    }

    #[test]
    fn odd_names_survive_quoting() {
        for name in [
            "a \"b\" c",
            "$(rm -rf /)",
            "back\\slash/path",
            "🦀 crab",
            "semi; colon",
            "new\nline",
        ] {
            let cmd = claude_command("claude", Launch::Fresh, &id(), name, Path::new("/s"), None);
            assert_eq!(shlex::split(&cmd).unwrap()[4], name);
        }
    }

    #[test]
    fn fresh_launch_ends_with_the_prompt_after_a_separator() {
        let prompt = "- fix the $HOME 'quote'\nsecond line";
        let cmd = claude_command(
            "claude",
            Launch::Fresh,
            &id(),
            "n",
            Path::new("/s"),
            Some(prompt),
        );
        let args = shlex::split(&cmd).unwrap();
        assert_eq!(args[args.len() - 2..], ["--", prompt]);
        let blank = claude_command(
            "claude",
            Launch::Fresh,
            &id(),
            "n",
            Path::new("/s"),
            Some(" "),
        );
        assert!(!blank.contains(" -- "));
    }

    #[test]
    fn launch_resumes_last_prompted_conversation() {
        let mut s = Status {
            activity: Activity::Idle,
            at: 0,
            detail: None,
            pending_tool: None,
            last_message: None,
            prompted: true,
            resume_id: Some("after-clear".into()),
            conversations: vec![],
        };
        assert_eq!(
            launch_kind(Some(&s), &id()),
            Launch::Resume("after-clear".into())
        );
        s.resume_id = None;
        assert_eq!(
            launch_kind(Some(&s), &id()),
            Launch::Resume(id().to_string())
        );
    }

    #[test]
    fn pane_exports_koketang_env() {
        assert_eq!(
            pane_command(&id(), Path::new("/s/status dir"), None, "claude --x", true),
            "export KOKETANG_ID=1a2b3c4d-0000-4000-8000-000000000000 KOKETANG_STATUS_DIR='/s/status dir' KOKETANG_RUN=$$; exec claude --x"
        );
    }

    #[test]
    fn pane_turns_metrics_off_when_asked() {
        assert_eq!(
            pane_command(&id(), Path::new("/s"), None, "claude --x", false),
            "export KOKETANG_ID=1a2b3c4d-0000-4000-8000-000000000000 KOKETANG_STATUS_DIR=/s KOKETANG_RUN=$$ KOKETANG_METRICS=0; exec claude --x"
        );
    }

    #[test]
    fn launch_kind_needs_prompt() {
        let mut s = Status {
            activity: Activity::Idle,
            at: 0,
            detail: None,
            pending_tool: None,
            last_message: None,
            prompted: false,
            resume_id: None,
            conversations: vec![],
        };
        assert_eq!(launch_kind(None, &id()), Launch::Fresh);
        assert_eq!(launch_kind(Some(&s), &id()), Launch::Fresh);
        s.prompted = true;
        assert_eq!(
            launch_kind(Some(&s), &id()),
            Launch::Resume(id().to_string())
        );
    }

    #[test]
    fn pane_without_setup() {
        assert_eq!(
            pane_command(&id(), Path::new("/s"), None, "claude --x", true),
            "export KOKETANG_ID=1a2b3c4d-0000-4000-8000-000000000000 KOKETANG_STATUS_DIR=/s KOKETANG_RUN=$$; exec claude --x"
        );
    }

    #[test]
    fn pane_with_setup() {
        assert_eq!(
            pane_command(
                &id(),
                Path::new("/s"),
                Some("pnpm install"),
                "claude --x",
                true
            ),
            "export KOKETANG_ID=1a2b3c4d-0000-4000-8000-000000000000 KOKETANG_STATUS_DIR=/s KOKETANG_RUN=$$; pnpm install && exec claude --x || { echo; echo 'koketang: setup failed'; exec \"${SHELL:-sh}\"; }"
        );
    }

    #[test]
    fn settings_file_shape() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude-settings.json");
        write_hook_settings(&path, Path::new("/opt/kani don")).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let hooks = &v["hooks"];
        for e in [
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "Notification",
            "Stop",
        ] {
            assert_eq!(hooks[e][0]["hooks"][0]["type"], "command", "{e}");
            assert_eq!(
                hooks[e][0]["hooks"][0]["command"], "'/opt/kani don' hook",
                "{e}"
            );
        }
        assert_eq!(hooks["PreToolUse"][0]["matcher"], "*");
        assert_eq!(hooks["PostToolUse"][0]["matcher"], "*");
    }

    #[test]
    fn settings_include_statusline() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("s.json");
        write_hook_settings(&path, Path::new("/bin/kkt")).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["statusLine"]["type"], "command");
        assert_eq!(v["statusLine"]["command"], "/bin/kkt statusline");
    }
}
