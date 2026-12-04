use std::path::{Component, Path, PathBuf};

use anyhow::Context;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct Config {
    #[serde(default)]
    pub branch_prefix: String,
    #[serde(default = "yes")]
    pub animations: bool,
    #[serde(default = "yes")]
    pub metrics: bool,
    #[serde(default)]
    pub monthly_budget: Option<f64>,
    #[serde(default, rename = "project")]
    pub projects: Vec<ProjectConfig>,
}

fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Config {
            branch_prefix: String::new(),
            animations: true,
            metrics: true,
            monthly_budget: None,
            projects: Vec::new(),
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct ProjectConfig {
    pub path: String,
    #[serde(default)]
    pub copy: Vec<String>,
    pub setup: Option<String>,
    pub base: Option<String>,
    pub branch_prefix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProjectSettings {
    pub copy: Vec<String>,
    pub setup: Option<String>,
    pub base: Option<String>,
    pub branch_prefix: String,
}

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Config> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn settings_for(&self, repo: &Path, home: &Path) -> ProjectSettings {
        let repo = normalize(repo);
        let found = self
            .projects
            .iter()
            .find(|p| normalize(&expand_tilde(&p.path, home)) == repo);
        match found {
            Some(p) => ProjectSettings {
                copy: p.copy.clone(),
                setup: p.setup.clone(),
                base: p.base.clone(),
                branch_prefix: p
                    .branch_prefix
                    .clone()
                    .unwrap_or_else(|| self.branch_prefix.clone()),
            },
            None => ProjectSettings {
                branch_prefix: self.branch_prefix.clone(),
                ..Default::default()
            },
        }
    }
}

pub fn expand_tilde(p: &str, home: &Path) -> PathBuf {
    if p == "~" {
        home.to_path_buf()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(p)
    }
}

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"branch_prefix = ""

[[project]]
path          = "~/code/my-app"
copy          = ["apps/web/.env.local", ".claude/settings.local.json"]
setup         = "pnpm install"
base          = "origin/develop"
branch_prefix = "me/"
"#;

    fn write(content: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, content).unwrap();
        (dir, path)
    }

    #[test]
    fn missing_file_is_default() {
        let c = Config::load(Path::new("/nonexistent/kaninabe/config.toml")).unwrap();
        assert_eq!(c.branch_prefix, "");
        assert!(c.projects.is_empty());
    }

    #[test]
    fn animations_default_on_and_can_be_turned_off() {
        assert!(Config::default().animations);
        let c: Config = toml::from_str("").unwrap();
        assert!(c.animations);
        let c: Config = toml::from_str("animations = false").unwrap();
        assert!(!c.animations);
        assert!(Config::default().metrics);
        assert!(c.metrics);
        let c: Config = toml::from_str("metrics = false").unwrap();
        assert!(!c.metrics);
        assert_eq!(Config::default().monthly_budget, None);
        let c: Config = toml::from_str("monthly_budget = 1000").unwrap();
        assert_eq!(c.monthly_budget, Some(1000.0));
    }

    #[test]
    fn parses_spec_example() {
        let (_d, path) = write(EXAMPLE);
        let c = Config::load(&path).unwrap();
        assert_eq!(c.branch_prefix, "");
        assert_eq!(c.projects.len(), 1);
        let p = &c.projects[0];
        assert_eq!(p.path, "~/code/my-app");
        assert_eq!(
            p.copy,
            vec!["apps/web/.env.local", ".claude/settings.local.json"]
        );
        assert_eq!(p.setup.as_deref(), Some("pnpm install"));
        assert_eq!(p.base.as_deref(), Some("origin/develop"));
        assert_eq!(p.branch_prefix.as_deref(), Some("me/"));
    }

    #[test]
    fn settings_match_by_expanded_path() {
        let c: Config = toml::from_str(
            r#"branch_prefix = "global/"
[[project]]
path = "~/code/app"
setup = "make"
branch_prefix = "me/"
"#,
        )
        .unwrap();
        let home = Path::new("/h");
        for repo in ["/h/code/app", "/h/code/app/"] {
            let s = c.settings_for(Path::new(repo), home);
            assert_eq!(s.setup.as_deref(), Some("make"));
            assert_eq!(s.branch_prefix, "me/");
        }
    }

    #[test]
    fn unmatched_repo_gets_defaults() {
        let c: Config = toml::from_str("branch_prefix = \"me/\"\n").unwrap();
        let s = c.settings_for(Path::new("/x/other"), Path::new("/h"));
        assert_eq!(
            s,
            ProjectSettings {
                copy: vec![],
                setup: None,
                base: None,
                branch_prefix: "me/".into()
            }
        );
    }

    #[test]
    fn bad_toml_is_error() {
        let (_d, path) = write("[[project]\n");
        let err = Config::load(&path).unwrap_err();
        assert!(format!("{err:#}").contains(&path.display().to_string()));
    }
}
