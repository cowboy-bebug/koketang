#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn git(dir: &Path, args: &[&str]) -> String {
	let out = Command::new("git")
		.arg("-C")
		.arg(dir)
		.args(["-c", "user.name=kn", "-c", "user.email=kn@example.com"])
		.args(args)
		.env("GIT_TERMINAL_PROMPT", "0")
		.output()
		.unwrap();
	assert!(
		out.status.success(),
		"git {args:?} failed: {}",
		String::from_utf8_lossy(&out.stderr)
	);
	String::from_utf8_lossy(&out.stdout).into_owned()
}

pub struct Repo {
	pub tmp: tempfile::TempDir,
	pub work: PathBuf,
	pub origin: PathBuf,
}

pub fn repo_with_remote() -> Repo {
	let tmp = tempfile::tempdir().unwrap();
	let root = tmp.path().canonicalize().unwrap();
	let origin = root.join("origin.git");
	let work = root.join("app");
	git(
		&root,
		&[
			"init",
			"-q",
			"--bare",
			"-b",
			"main",
			origin.to_str().unwrap(),
		],
	);
	git(
		&root,
		&[
			"clone",
			"-q",
			origin.to_str().unwrap(),
			work.to_str().unwrap(),
		],
	);
	git(&work, &["checkout", "-q", "-b", "main"]);
	std::fs::write(work.join("README"), "hi\n").unwrap();
	git(&work, &["add", "README"]);
	git(&work, &["commit", "-q", "-m", "init"]);
	git(&work, &["push", "-q", "-u", "origin", "main"]);
	git(&work, &["remote", "set-head", "origin", "main"]);
	Repo { tmp, work, origin }
}

pub fn repo_without_remote() -> (tempfile::TempDir, PathBuf) {
	let tmp = tempfile::tempdir().unwrap();
	let work = tmp.path().canonicalize().unwrap().join("solo");
	std::fs::create_dir(&work).unwrap();
	git(&work, &["init", "-q", "-b", "main"]);
	std::fs::write(work.join("README"), "hi\n").unwrap();
	git(&work, &["add", "README"]);
	git(&work, &["commit", "-q", "-m", "init"]);
	(tmp, work)
}
