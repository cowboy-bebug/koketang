use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forge {
    GitHub,
    GitLab,
}

fn host(url: &str) -> Option<&str> {
    let rest = match url.split_once("://") {
        Some((_, rest)) => rest.split('/').next()?,
        None => url.split_once(':')?.0,
    };
    let host = rest.rsplit('@').next()?;
    Some(host.split(':').next().unwrap_or(host))
}

pub fn forge_for(url: &str) -> Option<Forge> {
    let host = host(url)?.to_ascii_lowercase();
    if host == "github.com" {
        Some(Forge::GitHub)
    } else if host.contains("gitlab") {
        Some(Forge::GitLab)
    } else {
        None
    }
}

fn first_number(json: &str, key: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.as_array()?.first()?.get(key)?.as_u64()
}

pub fn parse_gh(json: &str) -> Option<String> {
    first_number(json, "number").map(|n| format!("#{n}"))
}

pub fn parse_glab(json: &str) -> Option<String> {
    first_number(json, "iid").map(|n| format!("!{n}"))
}

pub fn lookup(worktree: &Path, branch: &str, forge: Forge) -> Option<String> {
    let mut cmd = match forge {
        Forge::GitHub => {
            let mut c = Command::new("gh");
            c.args([
                "pr", "list", "--head", branch, "--state", "open", "--json", "number", "--limit",
                "1",
            ]);
            c
        }
        Forge::GitLab => {
            let mut c = Command::new("glab");
            c.args(["mr", "list", "--source-branch", branch, "--output", "json"]);
            c
        }
    };
    let out = cmd
        .current_dir(worktree)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_PROMPT", "1")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    match forge {
        Forge::GitHub => parse_gh(&text),
        Forge::GitLab => parse_glab(&text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forges() {
        assert_eq!(
            forge_for("git@github.com:cowboy-bebug/koketang.git"),
            Some(Forge::GitHub)
        );
        assert_eq!(
            forge_for("https://github.com/cowboy-bebug/koketang"),
            Some(Forge::GitHub)
        );
        assert_eq!(
            forge_for("git@gitlab.com:group/app.git"),
            Some(Forge::GitLab)
        );
        assert_eq!(
            forge_for("https://gitlab.example.org/group/app.git"),
            Some(Forge::GitLab)
        );
        assert_eq!(
            forge_for("ssh://git@gitlab.com/group/app.git"),
            Some(Forge::GitLab)
        );
        assert_eq!(forge_for("/tmp/origin.git"), None);
        assert_eq!(forge_for("https://example.com/github.com.git"), None);
    }

    #[test]
    fn gh_output() {
        assert_eq!(parse_gh(r#"[{"number":12}]"#).as_deref(), Some("#12"));
        assert_eq!(parse_gh("[]"), None);
        assert_eq!(parse_gh("garbage"), None);
    }

    #[test]
    fn glab_output() {
        assert_eq!(
            parse_glab(r#"[{"iid":961,"title":"x"}]"#).as_deref(),
            Some("!961")
        );
        assert_eq!(parse_glab("[]"), None);
        assert_eq!(parse_glab("garbage"), None);
    }
}
