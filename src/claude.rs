use std::path::Path;

use anyhow::{Context, Result};
use uuid::Uuid;

use crate::status::Status;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
	Fresh,
	Resume,
}

pub fn launch_kind(status: Option<&Status>) -> Launch {
	match status {
		Some(s) if s.prompted => Launch::Resume,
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
) -> String {
	let flag = match launch {
		Launch::Fresh => "--session-id",
		Launch::Resume => "--resume",
	};
	format!(
		"{} {flag} {id} --name {} --settings {}",
		quote(program),
		quote(name),
		quote(&settings.to_string_lossy())
	)
}

pub fn pane_command(setup: Option<&str>, claude: &str) -> String {
	match setup {
		None => format!("exec {claude}"),
		Some(setup) => format!(
			"{setup} && exec {claude} || {{ echo; echo 'kaninabe: setup failed'; exec \"${{SHELL:-sh}}\"; }}"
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
			Launch::Resume,
			&id(),
			"vet partner",
			Path::new("/s/h.json"),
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
			let cmd = claude_command("claude", Launch::Fresh, &id(), name, Path::new("/s"));
			assert_eq!(shlex::split(&cmd).unwrap()[4], name);
		}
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
		};
		assert_eq!(launch_kind(None), Launch::Fresh);
		assert_eq!(launch_kind(Some(&s)), Launch::Fresh);
		s.prompted = true;
		assert_eq!(launch_kind(Some(&s)), Launch::Resume);
	}

	#[test]
	fn pane_without_setup() {
		assert_eq!(pane_command(None, "claude --x"), "exec claude --x");
	}

	#[test]
	fn pane_with_setup() {
		assert_eq!(
			pane_command(Some("pnpm install"), "claude --x"),
			"pnpm install && exec claude --x || { echo; echo 'kaninabe: setup failed'; exec \"${SHELL:-sh}\"; }"
		);
	}

	#[test]
	fn settings_file_shape() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("claude-settings.json");
		write_hook_settings(&path, Path::new("/opt/kani nabe")).unwrap();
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
				hooks[e][0]["hooks"][0]["command"], "'/opt/kani nabe' hook",
				"{e}"
			);
		}
		assert_eq!(hooks["PreToolUse"][0]["matcher"], "*");
		assert_eq!(hooks["PostToolUse"][0]["matcher"], "*");
	}
}
