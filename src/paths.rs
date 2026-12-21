use std::path::{Path, PathBuf};

use anyhow::Context;
use etcetera::base_strategy::{BaseStrategy, Xdg};

pub const NAME: &str = "koketang";

pub fn var(key: &str) -> Option<String> {
    std::env::var(format!("KOKETANG_{key}")).ok()
}

pub struct Paths {
    pub config_file: PathBuf,
    pub state_file: PathBuf,
    pub status_dir: PathBuf,
    pub log_dir: PathBuf,
    pub tmux_conf: PathBuf,
    pub claude_settings: PathBuf,
    pub lock_file: PathBuf,
    pub global_dir: PathBuf,
    pub worktrees_dir: PathBuf,
    pub history_file: PathBuf,
    pub todos_file: PathBuf,
}

impl Paths {
    pub fn from_env() -> anyhow::Result<Paths> {
        let xdg = Xdg::new().context("could not find the home directory")?;
        let state = xdg
            .state_dir()
            .unwrap_or_else(|| xdg.home_dir().join(".local/state"));
        Ok(Paths::with_roots(
            &xdg.config_dir(),
            &state,
            &xdg.data_dir(),
        ))
    }

    pub fn with_roots(config: &Path, state: &Path, data: &Path) -> Paths {
        let config = config.join(NAME);
        let state = state.join(NAME);
        let data = data.join(NAME);
        let lock = state.join(format!("{NAME}.lock"));
        Paths {
            config_file: config.join("config.toml"),
            state_file: state.join("state.json"),
            status_dir: state.join("status"),
            log_dir: state.join("log"),
            tmux_conf: state.join("tmux.conf"),
            claude_settings: state.join("claude-settings.json"),
            lock_file: lock,
            global_dir: data.join("global"),
            worktrees_dir: data.join("worktrees"),
            history_file: state.join("history.jsonl"),
            todos_file: state.join("todos.json"),
        }
    }

    pub fn ensure_dirs(&self) -> anyhow::Result<()> {
        for dir in [
            &self.status_dir,
            &self.log_dir,
            &self.global_dir,
            &self.worktrees_dir,
        ] {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        if let Some(parent) = self.config_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_roots_layout() {
        let p = Paths::with_roots(Path::new("/c"), Path::new("/s"), Path::new("/d"));
        assert_eq!(p.config_file, Path::new("/c/koketang/config.toml"));
        assert_eq!(p.state_file, Path::new("/s/koketang/state.json"));
        assert_eq!(p.status_dir, Path::new("/s/koketang/status"));
        assert_eq!(p.global_dir, Path::new("/d/koketang/global"));
        assert_eq!(p.worktrees_dir, Path::new("/d/koketang/worktrees"));
        assert_eq!(p.lock_file, Path::new("/s/koketang/koketang.lock"));
    }
}
