use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

pub const TMUX_CONF: &str = "set -g status on
set -g status-position bottom
set -g status-style \"bg=yellow,fg=black\"
set -g status-left-length 120
set -g status-left \" koketang │ #[bold]#{@kkt_label}#[nobold]#{?#{==:#{window_index},1}, · shell,} \"
set -g status-right \"shift-↑ scroll · ctrl-q detach \"
set -g window-status-format \"\"
set -g window-status-current-format \"\"
set -g prefix None
unbind C-b
bind -n C-q detach-client
set -g escape-time 0
set -g focus-events on
set -g history-limit 50000
set -g window-size latest
set -g default-terminal \"tmux-256color\"
set -g remain-on-exit off
set -g mouse on
bind -n S-Up copy-mode -e \\; send-keys -X scroll-up
bind -n S-PageUp copy-mode -eu
bind -n S-Down if -F '#{pane_in_mode}' 'send-keys -X scroll-down' 'send-keys S-Down'
bind -n S-PageDown if -F '#{pane_in_mode}' 'send-keys -X page-down' 'send-keys S-PageDown'
";

#[derive(Debug, Clone)]
pub struct Tmux {
    pub socket: String,
    pub conf: PathBuf,
}

pub fn available() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

impl Tmux {
    fn command(&self) -> Command {
        let mut c = Command::new("tmux");
        c.arg("-L").arg(&self.socket).arg("-f").arg(&self.conf);
        c.env_remove("TMUX");
        c
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        let out = self.command().args(args).output().context("running tmux")?;
        if !out.status.success() {
            bail!(
                "tmux {} failed: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn write_conf(&self) -> Result<()> {
        std::fs::write(&self.conf, TMUX_CONF)
            .with_context(|| format!("writing {}", self.conf.display()))
    }

    pub fn reload_conf(&self) -> Result<()> {
        let conf = self.conf.to_string_lossy();
        let out = self
            .command()
            .args(["source-file", &conf])
            .output()
            .context("running tmux")?;
        if out.status.success() || means_no_server(&String::from_utf8_lossy(&out.stderr)) {
            return Ok(());
        }
        bail!(
            "tmux source-file failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    pub fn new_session(&self, name: &str, cwd: &Path, command: &str) -> Result<()> {
        let cwd = cwd.to_string_lossy();
        self.run(&[
            "new-session",
            "-d",
            "-s",
            name,
            "-c",
            &cwd,
            "-x",
            "200",
            "-y",
            "50",
            "/bin/sh",
            "-c",
            command,
        ])?;
        Ok(())
    }

    pub fn live_sessions(&self) -> Result<Vec<String>> {
        let out = self
            .command()
            .args(["list-sessions", "-F", "#{session_name}"])
            .output()
            .context("running tmux")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if means_no_server(&stderr) {
                return Ok(Vec::new());
            }
            bail!("tmux list-sessions failed: {}", stderr.trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(String::from)
            .collect())
    }

    pub fn rename_old_sessions(&self) -> Result<()> {
        for name in self.live_sessions()? {
            if let Some(id) = name.strip_prefix("kn-") {
                self.run(&[
                    "rename-session",
                    "-t",
                    &format!("={name}"),
                    &format!("kkt-{id}"),
                ])?;
            }
        }
        Ok(())
    }

    pub fn kill_session(&self, name: &str) -> Result<()> {
        if !self.live_sessions()?.iter().any(|s| s == name) {
            return Ok(());
        }
        self.run(&["kill-session", "-t", &format!("={name}")])?;
        Ok(())
    }

    pub fn capture(&self, name: &str) -> Result<String> {
        self.run(&[
            "capture-pane",
            "-p",
            "-e",
            "-J",
            "-t",
            &format!("={name}:0"),
        ])
    }

    pub fn resize(&self, name: &str, width: u16, height: u16) -> Result<()> {
        self.run(&[
            "resize-window",
            "-t",
            &format!("={name}:0"),
            "-x",
            &width.to_string(),
            "-y",
            &height.to_string(),
        ])?;
        Ok(())
    }

    pub fn ensure_shell_window(&self, name: &str, cwd: &Path) -> Result<()> {
        let windows = self.run(&[
            "list-windows",
            "-t",
            &format!("={name}"),
            "-F",
            "#{window_index}",
        ])?;
        if windows.lines().any(|w| w == "1") {
            return Ok(());
        }
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "sh".into());
        self.run(&[
            "new-window",
            "-d",
            "-t",
            &format!("={name}:1"),
            "-n",
            "shell",
            "-c",
            &cwd.to_string_lossy(),
            &shell,
        ])?;
        Ok(())
    }

    pub fn attach_command(&self, name: &str, window: u8, label: &str) -> Command {
        let mut c = self.command();
        c.args([
            "set-option",
            "-w",
            "-t",
            &format!("={name}:0"),
            "window-size",
            "latest",
            ";",
        ]);
        c.args([
            "set-option",
            "-t",
            &format!("={name}:"),
            "@kkt_label",
            label,
            ";",
        ]);
        c.args(["select-window", "-t", &format!("={name}:{window}"), ";"]);
        c.args(["attach-session", "-t", &format!("={name}")]);
        c
    }
}

pub fn socket_name(env: Option<String>, running: impl Fn(&str) -> bool) -> String {
    use crate::paths::{NAME, OLD_NAME};
    if let Some(s) = env.filter(|s| !s.is_empty()) {
        return s;
    }
    if !running(NAME) && running(OLD_NAME) {
        return OLD_NAME.into();
    }
    NAME.into()
}

pub fn server_running(socket: &str) -> bool {
    Command::new("tmux")
        .args(["-L", socket, "list-sessions"])
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn means_no_server(stderr: &str) -> bool {
    stderr.contains("no server running")
        || (stderr.contains("error connecting to") && stderr.contains("No such file or directory"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_name_defaults_and_overrides() {
        let none = |_: &str| false;
        assert_eq!(socket_name(None, none), "koketang");
        assert_eq!(socket_name(Some("".into()), none), "koketang");
        assert_eq!(socket_name(Some("kkt-sample".into()), none), "kkt-sample");
    }

    #[test]
    fn sessions_on_the_old_socket_keep_it_in_use() {
        let old = |s: &str| s == "kanidon";
        let both = |_: &str| true;
        assert_eq!(socket_name(None, old), "kanidon");
        assert_eq!(socket_name(None, both), "koketang");
        assert_eq!(socket_name(Some("kkt-sample".into()), old), "kkt-sample");
    }

    #[test]
    fn only_missing_server_means_no_sessions() {
        assert!(means_no_server(
            "no server running on /private/tmp/tmux-502/koketang\n"
        ));
        assert!(means_no_server(
            "error connecting to /private/tmp/tmux-502/koketang (No such file or directory)\n"
        ));
        assert!(!means_no_server(
            "protocol version mismatch (client 8, server 7)\n"
        ));
        assert!(!means_no_server("server exited unexpectedly\n"));
    }
}
