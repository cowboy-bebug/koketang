use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Result, bail};

#[derive(Debug, Clone, PartialEq)]
pub struct Base {
    pub rev: String,
    pub warning: Option<String>,
}

fn run(dir: &Path, args: &[&str]) -> Result<Output> {
    Ok(Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()?)
}

fn ok(dir: &Path, args: &[&str]) -> Result<String> {
    let out = run(dir, args)?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn ref_exists(repo: &Path, r: &str) -> bool {
    run(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{r}^{{commit}}"),
        ],
    )
    .map(|o| o.status.success())
    .unwrap_or(false)
}

pub fn toplevel(dir: &Path) -> Result<PathBuf> {
    Ok(PathBuf::from(ok(dir, &["rev-parse", "--show-toplevel"])?))
}

pub fn origin_url(repo: &Path) -> Option<String> {
    ok(repo, &["remote", "get-url", "origin"]).ok()
}

pub fn resolve_base(repo: &Path, configured: Option<&str>) -> Result<Base> {
    if let Some(c) = configured {
        return Ok(Base {
            rev: c.to_string(),
            warning: None,
        });
    }
    let mut fetch_failed = false;
    if origin_url(repo).is_some() {
        fetch_failed = fetch(repo).is_err();
        let remote = ok(
            repo,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )
        .ok()
        .filter(|r| ref_exists(repo, r))
        .or_else(|| {
            ["origin/main", "origin/master"]
                .into_iter()
                .find(|r| ref_exists(repo, r))
                .map(String::from)
        });
        if let Some(rev) = remote {
            let warning = fetch_failed.then(|| {
                format!(
                    "fetch failed, using local {}",
                    rev.strip_prefix("origin/").unwrap_or(&rev)
                )
            });
            return Ok(Base { rev, warning });
        }
    }
    let rev = ["main", "master"]
        .into_iter()
        .find(|r| ref_exists(repo, &format!("refs/heads/{r}")))
        .map(String::from)
        .map_or_else(|| ok(repo, &["symbolic-ref", "--short", "HEAD"]), Ok)?;
    let warning = fetch_failed.then(|| format!("fetch failed, using local {rev}"));
    Ok(Base { rev, warning })
}

pub fn branch_exists(repo: &Path, branch: &str) -> bool {
    ref_exists(repo, &format!("refs/heads/{branch}"))
}

pub fn worktree_add(repo: &Path, path: &Path, branch: &str, base: &str) -> Result<()> {
    let path = path.to_string_lossy();
    ok(
        repo,
        &[
            "worktree",
            "add",
            "--quiet",
            "--no-track",
            "-b",
            branch,
            &path,
            base,
        ],
    )?;
    Ok(())
}

pub fn worktree_remove(repo: &Path, path: &Path) -> Result<()> {
    if path.exists() {
        ok(
            repo,
            &["worktree", "remove", "--force", &path.to_string_lossy()],
        )?;
    }
    ok(repo, &["worktree", "prune"])?;
    Ok(())
}

pub fn uncommitted(worktree: &Path) -> Result<Vec<String>> {
    let out = ok(
        worktree,
        &["status", "--porcelain", "--untracked-files=all"],
    )?;
    Ok(out
        .lines()
        .filter(|l| l.len() > 3)
        .map(|l| l[3..].to_string())
        .collect())
}

pub fn branch_safe_to_delete(repo: &Path, branch: &str, base: &str) -> Result<bool> {
    let n = ok(
        repo,
        &["rev-list", "--count", branch, "--not", base, "--remotes"],
    )?;
    Ok(n.trim() == "0")
}

pub fn delete_branch(repo: &Path, branch: &str) -> Result<()> {
    if branch_exists(repo, branch) {
        ok(repo, &["branch", "-D", branch])?;
    }
    Ok(())
}

pub fn merge_base(worktree: &Path, base: &str) -> Result<String> {
    ok(worktree, &["merge-base", base, "HEAD"])
}

fn untracked(worktree: &Path) -> Result<Vec<PathBuf>> {
    let out = ok(
        worktree,
        &["ls-files", "-z", "--others", "--exclude-standard"],
    )?;
    Ok(out
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(|p| worktree.join(p))
        .collect())
}

fn line_count(path: &Path) -> u32 {
    const MAX: u64 = 4 * 1024 * 1024;
    if std::fs::metadata(path).map_or(true, |m| !m.is_file() || m.len() > MAX) {
        return 0;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return 0;
    };
    if bytes.contains(&0) || bytes.is_empty() {
        return 0;
    }
    let newlines = bytes.iter().filter(|b| **b == b'\n').count() as u32;
    newlines + u32::from(bytes.last() != Some(&b'\n'))
}

pub fn shortstat(worktree: &Path, base: &str) -> Result<(u32, u32)> {
    let mb = merge_base(worktree, base)?;
    let out = ok(worktree, &["diff", "--shortstat", &mb])?;
    let count = |word: &str| {
        out.split(',')
            .find(|part| part.contains(word))
            .and_then(|part| part.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    };
    let added: u32 = untracked(worktree)?.iter().map(|p| line_count(p)).sum();
    Ok((count("insertion") + added, count("deletion")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub code: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub ahead: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitStatus {
    pub branch: String,
    pub base: String,
    pub ahead: usize,
    pub untracked: Vec<String>,
    pub changes: Vec<Change>,
    pub commits: Vec<Commit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    Commit(String),
    Change(String),
    Untracked(String),
}

fn commits(worktree: &Path, range: &[&str], ahead: bool) -> Result<Vec<Commit>> {
    let mut args = vec!["log", "--format=%h%x1f%s"];
    args.extend_from_slice(range);
    Ok(ok(worktree, &args)?
        .lines()
        .filter_map(|l| l.split_once('\x1f'))
        .map(|(h, s)| Commit {
            hash: h.to_string(),
            subject: s.to_string(),
            ahead,
        })
        .collect())
}

pub fn status(worktree: &Path, base: &str, base_limit: usize) -> Result<GitStatus> {
    let mb = merge_base(worktree, base)?;
    let branch = ok(worktree, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let porcelain = ok(
        worktree,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let mut untracked = Vec::new();
    let mut changes = Vec::new();
    let mut entries = porcelain.split('\0').filter(|e| e.len() > 3);
    while let Some(e) = entries.next() {
        let (xy, path) = e.split_at(3);
        let (x, y) = (xy.as_bytes()[0] as char, xy.as_bytes()[1] as char);
        if xy.starts_with("??") {
            untracked.push(path.to_string());
            continue;
        }
        if x == 'R' || x == 'C' {
            entries.next();
        }
        let code = if x != ' ' { x } else { y };
        changes.push(Change {
            code: code.to_string(),
            path: path.to_string(),
        });
    }
    let range = format!("{mb}..HEAD");
    let mut list = commits(worktree, &[&range], true)?;
    let ahead = list.len();
    let limit = format!("-n{base_limit}");
    list.extend(commits(worktree, &[&limit, &mb], false)?);
    Ok(GitStatus {
        branch,
        base: base.to_string(),
        ahead,
        untracked,
        changes,
        commits: list,
    })
}

fn item_args(item: &Item, color: bool) -> Vec<String> {
    let color = if color {
        "--color=always"
    } else {
        "--color=auto"
    };
    let v: Vec<&str> = match item {
        Item::Commit(h) => vec![
            "show",
            color,
            "--format=medium",
            "--patch-with-stat",
            "--diff-merges=first-parent",
            h,
        ],
        Item::Change(p) => vec!["diff", color, "HEAD", "--", p],
        Item::Untracked(p) => vec!["diff", color, "--no-index", "--", "/dev/null", p],
    };
    v.into_iter().map(String::from).collect()
}

pub fn detail(worktree: &Path, item: &Item) -> Result<String> {
    let args = item_args(item, true);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = run(worktree, &args)?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn item_command(worktree: &Path, item: &Item) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(worktree).args(item_args(item, false));
    cmd
}

const DIFF_SCRIPT: &str = r#"{ git diff --color=always "$1"; git ls-files -z --others --exclude-standard | xargs -0 -I{} git diff --color=always --no-index -- /dev/null {}; } | $(git var GIT_PAGER)"#;

pub fn diff_command(worktree: &Path, base: &str) -> Result<Command> {
    let mb = merge_base(worktree, base)?;
    let mut cmd = Command::new("sh");
    cmd.current_dir(worktree)
        .args(["-c", DIFF_SCRIPT, "sh", &mb]);
    Ok(cmd)
}

pub fn batch_ssh(env: Option<&str>, configured: Option<&str>) -> Option<String> {
    let set = |v: Option<&str>| v.is_some_and(|v| !v.trim().is_empty());
    if set(env) || set(configured) {
        return None;
    }
    Some("ssh -o BatchMode=yes -o ConnectTimeout=10".into())
}

fn fetch(repo: &Path) -> Result<()> {
    let configured = ok(repo, &["config", "core.sshCommand"]).ok();
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(repo)
        .args(["fetch", "--quiet", "origin"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null());
    if let Some(ssh) = batch_ssh(
        std::env::var("GIT_SSH_COMMAND").ok().as_deref(),
        configured.as_deref(),
    ) {
        cmd.env("GIT_SSH_COMMAND", ssh);
    }
    let out = cmd.output()?;
    if !out.status.success() {
        bail!(
            "git fetch failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_ssh_never_prompts_unless_user_configured_ssh() {
        assert_eq!(
            batch_ssh(None, None).as_deref(),
            Some("ssh -o BatchMode=yes -o ConnectTimeout=10")
        );
        assert_eq!(batch_ssh(Some("ssh -i k"), None), None);
        assert_eq!(batch_ssh(None, Some("ssh -i k")), None);
        assert_eq!(
            batch_ssh(Some(""), None).as_deref(),
            Some("ssh -o BatchMode=yes -o ConnectTimeout=10")
        );
    }
}
