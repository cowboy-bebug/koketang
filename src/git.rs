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
		fetch_failed = ok(repo, &["fetch", "--quiet", "origin"]).is_err();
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
	Ok((count("insertion"), count("deletion")))
}
