mod common;

use common::{git, repo_with_remote, repo_without_remote};
use kaninabe::git as kg;

#[test]
fn base_prefers_origin_head() {
    let r = repo_with_remote();
    let b = kg::resolve_base(&r.work, None).unwrap();
    assert_eq!(b.rev, "origin/main");
    assert_eq!(b.warning, None);
}

#[test]
fn base_configured_wins() {
    let r = repo_with_remote();
    git(
        &r.work,
        &["remote", "set-url", "origin", "/nonexistent/origin.git"],
    );
    let b = kg::resolve_base(&r.work, Some("origin/develop")).unwrap();
    assert_eq!(b.rev, "origin/develop");
    assert_eq!(b.warning, None);
}

#[test]
fn base_without_origin_uses_local_main() {
    let (_t, work) = repo_without_remote();
    let b = kg::resolve_base(&work, None).unwrap();
    assert_eq!(b.rev, "main");
    assert_eq!(b.warning, None);
}

#[test]
fn base_without_origin_or_main_uses_head_branch() {
    let (_t, work) = repo_without_remote();
    git(&work, &["branch", "-q", "-m", "trunk"]);
    let b = kg::resolve_base(&work, None).unwrap();
    assert_eq!(b.rev, "trunk");
}

#[test]
fn base_fetch_failure_warns() {
    let r = repo_with_remote();
    git(
        &r.work,
        &["remote", "set-url", "origin", "/nonexistent/origin.git"],
    );
    let b = kg::resolve_base(&r.work, None).unwrap();
    assert_eq!(b.warning.as_deref(), Some("fetch failed, using local main"));
    assert_eq!(b.rev, "origin/main");
}

#[test]
fn worktree_lifecycle() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/feature");
    kg::worktree_add(&r.work, &wt, "feature", "origin/main").unwrap();
    assert!(kg::branch_exists(&r.work, "feature"));
    std::fs::write(wt.join("notes.txt"), "a\nb\nc\n").unwrap();
    assert_eq!(kg::uncommitted(&wt).unwrap(), vec!["notes.txt"]);
    git(&wt, &["add", "notes.txt"]);
    git(&wt, &["commit", "-q", "-m", "notes"]);
    assert!(kg::uncommitted(&wt).unwrap().is_empty());
    assert_eq!(kg::shortstat(&wt, "origin/main").unwrap(), (3, 0));
    kg::worktree_remove(&r.work, &wt).unwrap();
    assert!(!wt.exists());
}

#[test]
fn shortstat_counts_uncommitted_edits() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/edit");
    kg::worktree_add(&r.work, &wt, "edit", "origin/main").unwrap();
    assert_eq!(kg::shortstat(&wt, "origin/main").unwrap(), (0, 0));
    std::fs::write(wt.join("README"), "bye\n").unwrap();
    assert_eq!(kg::shortstat(&wt, "origin/main").unwrap(), (1, 1));
}

#[test]
fn new_branch_has_no_upstream() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/nt");
    kg::worktree_add(&r.work, &wt, "nt", "origin/main").unwrap();
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&wt)
        .args(["rev-parse", "--abbrev-ref", "@{upstream}"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn remove_missing_worktree_is_ok() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/gone");
    kg::worktree_add(&r.work, &wt, "gone", "origin/main").unwrap();
    std::fs::remove_dir_all(&wt).unwrap();
    kg::worktree_remove(&r.work, &wt).unwrap();
    assert!(!git(&r.work, &["worktree", "list"]).contains("wt/gone"));
}

#[test]
fn safe_delete_rules() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/safe");
    kg::worktree_add(&r.work, &wt, "safe", "origin/main").unwrap();
    assert!(kg::branch_safe_to_delete(&r.work, "safe", "origin/main").unwrap());
    std::fs::write(wt.join("x"), "x\n").unwrap();
    git(&wt, &["add", "x"]);
    git(&wt, &["commit", "-q", "-m", "x"]);
    assert!(!kg::branch_safe_to_delete(&r.work, "safe", "origin/main").unwrap());
    git(&wt, &["push", "-q", "origin", "safe"]);
    assert!(kg::branch_safe_to_delete(&r.work, "safe", "origin/main").unwrap());
    kg::worktree_remove(&r.work, &wt).unwrap();
    kg::delete_branch(&r.work, "safe").unwrap();
    assert!(!kg::branch_exists(&r.work, "safe"));
}

#[test]
fn delete_missing_branch_is_ok() {
    let r = repo_with_remote();
    kg::delete_branch(&r.work, "never-existed").unwrap();
}

#[test]
fn toplevel_from_subdir() {
    let r = repo_with_remote();
    let sub = r.work.join("a/b");
    std::fs::create_dir_all(&sub).unwrap();
    assert_eq!(kg::toplevel(&sub).unwrap(), r.work);
}

#[test]
fn toplevel_outside_repo_errs() {
    let t = tempfile::tempdir().unwrap();
    assert!(kg::toplevel(t.path()).is_err());
}

#[test]
fn origin_url_and_merge_base() {
    let r = repo_with_remote();
    assert_eq!(kg::origin_url(&r.work).as_deref(), r.origin.to_str());
    let (_t, solo) = repo_without_remote();
    assert_eq!(kg::origin_url(&solo), None);
    let head = git(&r.work, &["rev-parse", "HEAD"]);
    assert_eq!(kg::merge_base(&r.work, "origin/main").unwrap(), head.trim());
}

#[test]
fn shortstat_counts_untracked_files() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/untracked");
    kg::worktree_add(&r.work, &wt, "untracked", "origin/main").unwrap();
    std::fs::write(wt.join("new file.txt"), "a\nb").unwrap();
    std::fs::write(wt.join("README"), "bye\n").unwrap();
    assert_eq!(kg::shortstat(&wt, "origin/main").unwrap(), (3, 1));
}

#[test]
fn diff_command_includes_untracked_files() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/diffcmd");
    kg::worktree_add(&r.work, &wt, "diffcmd", "origin/main").unwrap();
    std::fs::write(wt.join("new file.txt"), "fresh\n").unwrap();
    std::fs::write(wt.join("README"), "bye\n").unwrap();
    let out = kg::diff_command(&wt, "origin/main")
        .unwrap()
        .env("GIT_PAGER", "cat")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("new file.txt"), "{text}");
    assert!(text.contains("fresh"), "{text}");
    assert!(text.contains("bye"), "{text}");
}

#[test]
fn committing_keeps_the_diff_against_the_fork_point() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/commit");
    kg::worktree_add(&r.work, &wt, "commit", "origin/main").unwrap();
    std::fs::write(wt.join("README"), "bye\n").unwrap();
    git(&wt, &["commit", "-qam", "edit"]);
    assert_eq!(kg::shortstat(&wt, "origin/main").unwrap(), (1, 1));
    std::fs::write(wt.join("NEW"), "one\ntwo\n").unwrap();
    assert_eq!(kg::shortstat(&wt, "origin/main").unwrap(), (3, 1));
    let out = kg::diff_command(&wt, "origin/main")
        .unwrap()
        .env("GIT_PAGER", "cat")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("bye") && text.contains("two"), "{text}");
}

#[test]
fn status_lists_untracked_changes_and_commits() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/status");
    kg::worktree_add(&r.work, &wt, "status", "origin/main").unwrap();
    std::fs::write(wt.join("README"), "bye\n").unwrap();
    git(&wt, &["commit", "-qam", "say bye"]);
    std::fs::write(wt.join("README"), "bye again\n").unwrap();
    std::fs::write(wt.join("NEW"), "new\n").unwrap();
    let s = kg::status(&wt, "origin/main", 10).unwrap();
    assert_eq!(s.branch, "status");
    assert_eq!(s.ahead, 1);
    assert_eq!(s.untracked, ["NEW"]);
    assert_eq!(
        s.changes,
        [kg::Change {
            code: "M".into(),
            path: "README".into()
        }]
    );
    assert_eq!(s.commits[0].subject, "say bye");
    assert!(s.commits[0].ahead);
    assert!(s.commits.len() > 1);
    assert!(s.commits[1..].iter().all(|c| !c.ahead));
}

#[test]
fn detail_shows_a_commit_a_change_and_an_untracked_file() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/detail");
    kg::worktree_add(&r.work, &wt, "detail", "origin/main").unwrap();
    std::fs::write(wt.join("README"), "bye\n").unwrap();
    git(&wt, &["commit", "-qam", "say bye"]);
    std::fs::write(wt.join("README"), "bye again\n").unwrap();
    std::fs::write(wt.join("NEW"), "fresh line\n").unwrap();
    let s = kg::status(&wt, "origin/main", 10).unwrap();
    let plain = |item: kg::Item| strip(&kg::detail(&wt, &item).unwrap());
    let commit = plain(kg::Item::Commit(s.commits[0].hash.clone()));
    assert!(commit.contains("Author:"), "{commit}");
    assert!(
        commit.contains("say bye") && commit.contains("+bye"),
        "{commit}"
    );
    let change = plain(kg::Item::Change("README".into()));
    assert!(change.contains("+bye again"), "{change}");
    let new = plain(kg::Item::Untracked("NEW".into()));
    assert!(new.contains("+fresh line"), "{new}");
}

fn strip(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn detail_shows_the_patch_a_merge_brought_in() {
    let r = repo_with_remote();
    let wt = r.tmp.path().canonicalize().unwrap().join("wt/merge");
    kg::worktree_add(&r.work, &wt, "merge", "origin/main").unwrap();
    git(&wt, &["checkout", "-qb", "side"]);
    std::fs::write(wt.join("SIDE"), "from the side branch\n").unwrap();
    git(&wt, &["add", "SIDE"]);
    git(&wt, &["commit", "-qm", "side work"]);
    git(&wt, &["checkout", "-q", "merge"]);
    std::fs::write(wt.join("MAIN"), "main line\n").unwrap();
    git(&wt, &["add", "MAIN"]);
    git(&wt, &["commit", "-qm", "main work"]);
    git(&wt, &["merge", "-q", "--no-ff", "-m", "merge side", "side"]);
    let s = kg::status(&wt, "origin/main", 10).unwrap();
    assert_eq!(s.commits[0].subject, "merge side");
    let merge = strip(&kg::detail(&wt, &kg::Item::Commit(s.commits[0].hash.clone())).unwrap());
    assert!(merge.contains("+from the side branch"), "{merge}");
}
