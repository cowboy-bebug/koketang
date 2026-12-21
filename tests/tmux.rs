mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use koketang::tmux::{self, Tmux};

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
            "kkt-test-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..12]
        ),
        conf: dir.path().join("tmux.conf"),
    };
    tmux.write_conf(std::path::Path::new("/bin/koketang"))
        .unwrap();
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
    assert_eq!(
        text,
        tmux::conf(
            std::path::Path::new("/bin/koketang"),
            g.tmux.conf.parent().unwrap(),
            &g.tmux.socket
        )
    );
    assert!(text.contains("bind -n C-q detach-client\n"));
    assert!(text.contains("set -g prefix None\n"));
    assert!(text.contains("set -g focus-events on\n"));
    assert!(text.contains("set -g status on\n"));
    assert!(text.contains("set -g status-position bottom\n"));
    assert!(text.contains("ctrl-q detach"));
    assert!(text.contains("set -g mouse on\n"));
    assert!(text.contains("set -g status-style \"bg=yellow,fg=black\"\n"));
    assert!(text.contains("set -g status-left \" koketang │ #[bold]#{@kkt_label}"));
    assert!(text.contains("shift-↑ scroll"));
}

#[test]
fn session_roundtrip() {
    let g = setup();
    g.tmux
        .new_session("kkt-aaaa", &g.cwd, "printf 'hi\\n'; sleep 30")
        .unwrap();
    assert!(
        g.tmux
            .live_sessions()
            .unwrap()
            .contains(&"kkt-aaaa".to_string())
    );
    assert!(wait_for(|| g
        .tmux
        .capture("kkt-aaaa")
        .unwrap()
        .contains("hi")));
    g.tmux.kill_session("kkt-aaaa").unwrap();
    assert!(
        !g.tmux
            .live_sessions()
            .unwrap()
            .contains(&"kkt-aaaa".to_string())
    );
    g.tmux.kill_session("kkt-aaaa").unwrap();
}

#[test]
fn exact_name_matching() {
    let g = setup();
    g.tmux.new_session("kkt-aaaa1", &g.cwd, "sleep 30").unwrap();
    assert!(g.tmux.capture("kkt-aaaa").is_err());
    g.tmux.kill_session("kkt-aaaa").unwrap();
    assert!(
        g.tmux
            .live_sessions()
            .unwrap()
            .contains(&"kkt-aaaa1".to_string())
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
            "kkt-bbbb",
            &g.cwd,
            "printf '\\033[31mred\\033[0m\\n'; sleep 30",
        )
        .unwrap();
    assert!(wait_for(|| g
        .tmux
        .capture("kkt-bbbb")
        .unwrap()
        .contains("\u{1b}[31m")));
}

#[test]
fn resize_sets_window_size() {
    let g = setup();
    g.tmux.new_session("kkt-cccc", &g.cwd, "sleep 30").unwrap();
    g.tmux.resize("kkt-cccc", 80, 20).unwrap();
    let out = std::process::Command::new("tmux")
        .args([
            "-L",
            &g.tmux.socket,
            "display-message",
            "-p",
            "-t",
            "=kkt-cccc:0",
            "#{window_width}x#{window_height}",
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "80x20");
}

#[test]
fn shell_window_created_once() {
    let g = setup();
    g.tmux.new_session("kkt-dddd", &g.cwd, "sleep 30").unwrap();
    g.tmux.ensure_shell_window("kkt-dddd", &g.cwd).unwrap();
    g.tmux.ensure_shell_window("kkt-dddd", &g.cwd).unwrap();
    assert_eq!(windows(&g, "kkt-dddd"), 2);
}

#[test]
fn attach_command_shape() {
    let t = Tmux {
        socket: "s".into(),
        conf: PathBuf::from("/c/tmux.conf"),
    };
    let cmd = t.attach_command(
        "kkt-aaaa",
        1,
        "vet partner · consultation",
        3,
        Some("fafafa 1e1e1e"),
    );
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
            "-g",
            "@kkt_palette",
            "fafafa 1e1e1e",
            ";",
            "set-option",
            "-w",
            "-t",
            "=kkt-aaaa:0",
            "window-size",
            "latest",
            ";",
            "set-option",
            "-t",
            "=kkt-aaaa:",
            "@kkt_label",
            "vet partner · consultation",
            ";",
            "set-option",
            "-t",
            "=kkt-aaaa:",
            "@kkt_todos",
            "3",
            ";",
            "select-window",
            "-t",
            "=kkt-aaaa:1",
            ";",
            "attach-session",
            "-t",
            "=kkt-aaaa"
        ]
    );
    assert!(cmd.get_envs().any(|(k, v)| k == "TMUX" && v.is_none()));
}

#[test]
fn available_finds_tmux() {
    assert!(tmux::available());
}

#[test]
fn status_bar_names_the_session() {
    let g = setup();
    g.tmux.new_session("kkt-ffff", &g.cwd, "sleep 30").unwrap();
    let tmux = |args: &[&str]| {
        let out = std::process::Command::new("tmux")
            .args(["-L", &g.tmux.socket])
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    tmux(&[
        "set-option",
        "-t",
        "=kkt-ffff:",
        "@kkt_label",
        "vet partner · consultation",
    ]);
    let left = tmux(&[
        "display-message",
        "-p",
        "-t",
        "=kkt-ffff:0",
        "#{E:status-left}",
    ]);
    assert!(left.contains("koketang"), "{left}");
    assert!(left.contains("vet partner · consultation"), "{left}");
    assert!(!left.contains("shell"), "{left}");
    g.tmux.ensure_shell_window("kkt-ffff", &g.cwd).unwrap();
    let shell = tmux(&[
        "display-message",
        "-p",
        "-t",
        "=kkt-ffff:1",
        "#{E:status-left}",
    ]);
    assert!(shell.contains("shell"), "{shell}");
}

#[test]
fn reload_conf_updates_a_running_server() {
    let g = setup();
    g.tmux.new_session("kkt-gggg", &g.cwd, "sleep 30").unwrap();
    let status = || {
        let out = std::process::Command::new("tmux")
            .args(["-L", &g.tmux.socket, "show-options", "-gv", "status"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    std::process::Command::new("tmux")
        .args(["-L", &g.tmux.socket, "set-option", "-g", "status", "off"])
        .status()
        .unwrap();
    assert_eq!(status(), "off");
    g.tmux.reload_conf().unwrap();
    assert_eq!(status(), "on");
}

#[test]
fn reload_conf_without_a_server_is_fine() {
    let g = setup();
    g.tmux.reload_conf().unwrap();
}

#[test]
fn shift_arrows_scroll_back() {
    let g = setup();
    g.tmux.new_session("kkt-hhhh", &g.cwd, "sleep 30").unwrap();
    let keys = |key: &str| {
        let out = std::process::Command::new("tmux")
            .args(["-L", &g.tmux.socket, "list-keys", "-T", "root", key])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(keys("S-Up").contains("copy-mode -e"), "{}", keys("S-Up"));
    assert!(
        keys("S-PageUp").contains("copy-mode -eu"),
        "{}",
        keys("S-PageUp")
    );
    assert!(
        keys("S-Down").contains("pane_in_mode"),
        "{}",
        keys("S-Down")
    );
    assert!(
        keys("S-PageDown").contains("pane_in_mode"),
        "{}",
        keys("S-PageDown")
    );
}
