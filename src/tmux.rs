use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};

pub const TMUX_CONF: &str = "set -g status on
set -g status-position bottom
set -g status-style \"bg=yellow,fg=black\"
set -g status-left-length 120
set -g status-right-length 60
set -g status-left \" koketang │ #[bold]#{@kkt_label}#[nobold]#{?#{==:#{window_index},1}, · shell,}#{?#{@kkt_todos}, · ✎ #{@kkt_todos},} \"
set -g status-right \"shift-↑ scroll · alt-n todo · ctrl-q detach \"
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

    pub fn write_conf(&self, exe: &Path) -> Result<()> {
        let state = self.conf.parent().unwrap_or(Path::new("."));
        std::fs::write(&self.conf, conf(exe, state, &self.socket))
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
        let mut tries = 0;
        loop {
            let out = self
                .command()
                .args(["list-sessions", "-F", "#{session_name}"])
                .output()
                .context("running tmux")?;
            if out.status.success() {
                return Ok(String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(String::from)
                    .collect());
            }
            let stderr = String::from_utf8_lossy(&out.stderr);
            if means_no_server(&stderr) {
                return Ok(Vec::new());
            }
            // Killing the last session makes the server exit, and a query that
            // lands mid-shutdown gets this; asking again sees no server.
            if stderr.contains("server exited unexpectedly") && tries < 5 {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            bail!("tmux list-sessions failed: {}", stderr.trim());
        }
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

    pub fn attach_command(
        &self,
        name: &str,
        window: u8,
        label: &str,
        todos: usize,
        palette: Option<&str>,
    ) -> Command {
        let mut c = self.command();
        if let Some(p) = palette {
            c.args(["set-option", "-g", "@kkt_palette", p, ";"]);
        }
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
        c.args([
            "set-option",
            "-t",
            &format!("={name}:"),
            "@kkt_todos",
            &todos.to_string(),
            ";",
        ]);
        c.args(["select-window", "-t", &format!("={name}:{window}"), ";"]);
        c.args(["attach-session", "-t", &format!("={name}")]);
        c
    }
}

// The popup runs through the user's shell, whose startup files can point XDG
// at another state dir, and a server started under an older socket name hands
// its children a stale TMUX, so the capture command is told both.
// display-popup takes no formats for its size, so run-shell -C expands them
// first. The popup then covers the window exactly and repaints what it hides.
pub fn conf(exe: &Path, state: &Path, socket: &str) -> String {
    let arg = |s: &str| s.replace(['"', '\'', '\\', '$', '`', '#'], "");
    format!(
        "{TMUX_CONF}bind -n M-n run-shell -C \"display-popup -EE -B -x 0 -y #{{window_height}} -w #{{window_width}} -h #{{window_height}} -s bg=terminal,fg=terminal '\\\"{}\\\" todo \\\"{}\\\" \\\"{}\\\"'\"\n",
        arg(&exe.to_string_lossy()),
        arg(&state.to_string_lossy()),
        arg(socket)
    )
}

pub fn socket_name(env: Option<String>) -> String {
    env.filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::paths::NAME.into())
}

pub fn means_no_server(stderr: &str) -> bool {
    stderr.contains("no server running")
        || (stderr.contains("error connecting to") && stderr.contains("No such file or directory"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_binds_alt_n_to_the_capture_popup() {
        let text = conf(
            Path::new("/opt/my bin/koketang"),
            Path::new("/s/koketang"),
            "kkt",
        );
        assert!(text.starts_with(TMUX_CONF));
        assert!(text.ends_with(
            "bind -n M-n run-shell -C \"display-popup -EE -B -x 0 -y #{window_height} -w #{window_width} -h #{window_height} -s bg=terminal,fg=terminal '\\\"/opt/my bin/koketang\\\" todo \\\"/s/koketang\\\" \\\"kkt\\\"'\"\n"
        ));
        assert!(text.contains("alt-n todo"));
    }

    #[test]
    fn socket_name_defaults_and_overrides() {
        assert_eq!(socket_name(None), "koketang");
        assert_eq!(socket_name(Some("".into())), "koketang");
        assert_eq!(socket_name(Some("kkt-sample".into())), "kkt-sample");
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
