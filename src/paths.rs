use std::path::{Path, PathBuf};

use anyhow::Context;
use etcetera::base_strategy::{BaseStrategy, Xdg};

pub const NAME: &str = "koketang";
pub const OLD_NAME: &str = "kanidon";

pub fn var(key: &str) -> Option<String> {
    var_from(key, |k| std::env::var(k).ok())
}

fn var_from(key: &str, get: impl Fn(&str) -> Option<String>) -> Option<String> {
    get(&format!("KOKETANG_{key}")).or_else(|| get(&format!("KANIDON_{key}")))
}

fn home(root: &Path) -> PathBuf {
    let new = root.join(NAME);
    let old = root.join(OLD_NAME);
    if !new.exists() && old.exists() {
        old
    } else {
        new
    }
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
        let config = home(config);
        let state = home(state);
        let data = home(data);
        let name = state.file_name().unwrap_or_default().to_string_lossy();
        let lock = state.join(format!("{name}.lock"));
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

    #[test]
    fn folders_left_by_the_old_name_keep_being_used() {
        let d = tempfile::tempdir().unwrap();
        let (c, s, data) = (d.path().join("c"), d.path().join("s"), d.path().join("d"));
        std::fs::create_dir_all(s.join("kanidon")).unwrap();
        std::fs::create_dir_all(data.join("kanidon")).unwrap();
        std::fs::create_dir_all(data.join("koketang")).unwrap();
        let p = Paths::with_roots(&c, &s, &data);
        assert_eq!(p.config_file, c.join("koketang/config.toml"));
        assert_eq!(p.state_file, s.join("kanidon/state.json"));
        assert_eq!(p.lock_file, s.join("kanidon/kanidon.lock"));
        assert_eq!(p.worktrees_dir, data.join("koketang/worktrees"));
    }

    #[test]
    fn env_vars_fall_back_to_the_old_prefix() {
        let get = |k: &str| match k {
            "KOKETANG_ID" => Some("new".into()),
            "KOKETANG_RUN" | "KANIDON_RUN" => None,
            k if k.starts_with("KANIDON_") => Some("old".into()),
            _ => None,
        };
        assert_eq!(var_from("ID", get), Some("new".into()));
        assert_eq!(var_from("STATUS_DIR", get), Some("old".into()));
        assert_eq!(var_from("RUN", get), None);
    }
}
