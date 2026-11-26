mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kaninabe::tmux::{self, Tmux};

struct Guard {
	tmux: Tmux,
	_dir: tempfile::TempDir,
	cwd: PathBuf,
}

impl Drop for Guard {
	fn drop(&mut self) {
		common::kill_tmux_server(&self.tmux.socket);
	}
}

fn setup() -> Guard {
	let dir = tempfile::tempdir().unwrap();
	let tmux = Tmux {
		socket: format!(
			"kn-test-{}",
			&uuid::Uuid::new_v4().simple().to_string()[..12]
		),
		conf: dir.path().join("tmux.conf"),
	};
	tmux.write_conf().unwrap();
	let cwd = dir.path().canonicalize().unwrap();
	Guard {
		tmux,
		_dir: dir,
		cwd,
	}
}

fn wait_for(f: impl Fn() -> bool) -> bool {
	let start = Instant::now();
	while start.elapsed() < Duration::from_secs(3) {
		if f() {
			return true;
		}
		std::thread::sleep(Duration::from_millis(50));
	}
	false
}

fn windows(g: &Guard, name: &str) -> usize {
	let out = std::process::Command::new("tmux")
		.args([
			"-L",
			&g.tmux.socket,
			"list-windows",
			"-t",
			&format!("={name}"),
		])
		.output()
		.unwrap();
	String::from_utf8_lossy(&out.stdout).lines().count()
}

#[test]
fn conf_has_exact_lines() {
	let g = setup();
	let text = std::fs::read_to_string(&g.tmux.conf).unwrap();
	assert_eq!(text, tmux::TMUX_CONF);
	assert!(text.contains("bind -n C-q detach-client\n"));
	assert!(text.contains("set -g prefix None\n"));
	assert!(text.contains("set -g focus-events on\n"));
}

#[test]
fn session_roundtrip() {
	let g = setup();
	g.tmux
		.new_session("kn-aaaa", &g.cwd, "printf 'hi\\n'; sleep 30")
		.unwrap();
	assert!(
		g.tmux
			.live_sessions()
			.unwrap()
			.contains(&"kn-aaaa".to_string())
	);
	assert!(wait_for(|| g
		.tmux
		.capture("kn-aaaa")
		.unwrap()
		.contains("hi")));
	g.tmux.kill_session("kn-aaaa").unwrap();
	assert!(
		!g.tmux
			.live_sessions()
			.unwrap()
			.contains(&"kn-aaaa".to_string())
	);
	g.tmux.kill_session("kn-aaaa").unwrap();
}

#[test]
fn exact_name_matching() {
	let g = setup();
	g.tmux.new_session("kn-aaaa1", &g.cwd, "sleep 30").unwrap();
	assert!(g.tmux.capture("kn-aaaa").is_err());
	g.tmux.kill_session("kn-aaaa").unwrap();
	assert!(
		g.tmux
			.live_sessions()
			.unwrap()
			.contains(&"kn-aaaa1".to_string())
	);
}

#[test]
fn no_server_means_no_sessions() {
	let g = setup();
	assert!(g.tmux.live_sessions().unwrap().is_empty());
}

#[test]
fn capture_keeps_colour() {
	let g = setup();
	g.tmux
		.new_session(
			"kn-bbbb",
			&g.cwd,
			"printf '\\033[31mred\\033[0m\\n'; sleep 30",
		)
		.unwrap();
	assert!(wait_for(|| g
		.tmux
		.capture("kn-bbbb")
		.unwrap()
		.contains("\u{1b}[31m")));
}

#[test]
fn resize_sets_window_size() {
	let g = setup();
	g.tmux.new_session("kn-cccc", &g.cwd, "sleep 30").unwrap();
	g.tmux.resize("kn-cccc", 80, 20).unwrap();
	let out = std::process::Command::new("tmux")
		.args([
			"-L",
			&g.tmux.socket,
			"display-message",
			"-p",
			"-t",
			"=kn-cccc:0",
			"#{window_width}x#{window_height}",
		])
		.output()
		.unwrap();
	assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "80x20");
}

#[test]
fn shell_window_created_once() {
	let g = setup();
	g.tmux.new_session("kn-dddd", &g.cwd, "sleep 30").unwrap();
	g.tmux.ensure_shell_window("kn-dddd", &g.cwd).unwrap();
	g.tmux.ensure_shell_window("kn-dddd", &g.cwd).unwrap();
	assert_eq!(windows(&g, "kn-dddd"), 2);
}

#[test]
fn attach_command_shape() {
	let t = Tmux {
		socket: "s".into(),
		conf: PathBuf::from("/c/tmux.conf"),
	};
	let cmd = t.attach_command("kn-aaaa", 1);
	assert_eq!(cmd.get_program(), "tmux");
	let args: Vec<_> = cmd
		.get_args()
		.map(|a| a.to_string_lossy().into_owned())
		.collect();
	assert_eq!(
		args,
		[
			"-L",
			"s",
			"-f",
			"/c/tmux.conf",
			"set-option",
			"-w",
			"-t",
			"=kn-aaaa:0",
			"window-size",
			"latest",
			";",
			"select-window",
			"-t",
			"=kn-aaaa:1",
			";",
			"attach-session",
			"-t",
			"=kn-aaaa"
		]
	);
	assert!(cmd.get_envs().any(|(k, v)| k == "TMUX" && v.is_none()));
}

#[test]
fn available_finds_tmux() {
	assert!(tmux::available());
}
