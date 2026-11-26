use std::collections::HashSet;

use uuid::Uuid;

use crate::git::{Change, Commit, GitStatus, Item};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Untracked,
    Changes,
    Commits,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GitRow {
    Head,
    Base,
    Blank,
    Heading(Section, usize),
    Untracked(String),
    Change(Change),
    Commit(Commit),
    Divider,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GitView {
    pub id: Uuid,
    pub cursor: usize,
    pub scroll: u16,
    pub collapsed: HashSet<Section>,
    pub placed: bool,
}

impl GitView {
    pub fn new(id: Uuid) -> GitView {
        GitView {
            id,
            cursor: 0,
            scroll: 0,
            collapsed: HashSet::new(),
            placed: false,
        }
    }
}

pub fn rows(status: &GitStatus, collapsed: &HashSet<Section>) -> Vec<GitRow> {
    let mut out = vec![GitRow::Head, GitRow::Base, GitRow::Blank];
    let mut section = |s: Section, n: usize, items: Vec<GitRow>| {
        if n == 0 {
            return;
        }
        out.push(GitRow::Heading(s, n));
        if !collapsed.contains(&s) {
            out.extend(items);
        }
    };
    section(
        Section::Untracked,
        status.untracked.len(),
        status
            .untracked
            .iter()
            .cloned()
            .map(GitRow::Untracked)
            .collect(),
    );
    section(
        Section::Changes,
        status.changes.len(),
        status.changes.iter().cloned().map(GitRow::Change).collect(),
    );
    let mut commits = Vec::new();
    for (i, c) in status.commits.iter().enumerate() {
        if i > 0 && status.commits[i - 1].ahead && !c.ahead {
            commits.push(GitRow::Divider);
        }
        commits.push(GitRow::Commit(c.clone()));
    }
    section(Section::Commits, status.commits.len(), commits);
    out
}

pub fn selectable(row: &GitRow) -> bool {
    matches!(
        row,
        GitRow::Heading(..) | GitRow::Untracked(_) | GitRow::Change(_) | GitRow::Commit(_)
    )
}

pub fn item(row: &GitRow) -> Option<Item> {
    match row {
        GitRow::Untracked(p) => Some(Item::Untracked(p.clone())),
        GitRow::Change(c) => Some(Item::Change(c.path.clone())),
        GitRow::Commit(c) => Some(Item::Commit(c.hash.clone())),
        _ => None,
    }
}

pub fn section_of(rows: &[GitRow], at: usize) -> Option<Section> {
    rows.get(..=at)?.iter().rev().find_map(|r| match r {
        GitRow::Heading(s, _) => Some(*s),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(hash: &str, ahead: bool) -> Commit {
        Commit {
            hash: hash.into(),
            subject: format!("subject {hash}"),
            ahead,
        }
    }

    fn status() -> GitStatus {
        GitStatus {
            branch: "elim/x".into(),
            base: "origin/main".into(),
            ahead: 2,
            untracked: vec!["NEW".into()],
            changes: vec![Change {
                code: "M".into(),
                path: "README".into(),
            }],
            commits: vec![commit("a1", true), commit("a2", true), commit("b1", false)],
        }
    }

    #[test]
    fn rows_have_sections_and_a_fork_divider() {
        let r = rows(&status(), &HashSet::new());
        assert_eq!(
            r,
            [
                GitRow::Head,
                GitRow::Base,
                GitRow::Blank,
                GitRow::Heading(Section::Untracked, 1),
                GitRow::Untracked("NEW".into()),
                GitRow::Heading(Section::Changes, 1),
                GitRow::Change(status().changes[0].clone()),
                GitRow::Heading(Section::Commits, 3),
                GitRow::Commit(commit("a1", true)),
                GitRow::Commit(commit("a2", true)),
                GitRow::Divider,
                GitRow::Commit(commit("b1", false)),
            ]
        );
    }

    #[test]
    fn empty_sections_are_left_out_and_collapsed_ones_fold() {
        let mut s = status();
        s.untracked.clear();
        let folded: HashSet<Section> = [Section::Commits].into();
        let r = rows(&s, &folded);
        assert!(
            !r.iter()
                .any(|r| matches!(r, GitRow::Heading(Section::Untracked, _)))
        );
        assert_eq!(r.last(), Some(&GitRow::Heading(Section::Commits, 3)));
    }

    #[test]
    fn only_headings_files_and_commits_are_selectable() {
        let r = rows(&status(), &HashSet::new());
        let picked: Vec<usize> = (0..r.len()).filter(|&i| selectable(&r[i])).collect();
        assert_eq!(picked, [3, 4, 5, 6, 7, 8, 9, 11]);
        assert_eq!(item(&r[4]), Some(Item::Untracked("NEW".into())));
        assert_eq!(item(&r[6]), Some(Item::Change("README".into())));
        assert_eq!(item(&r[8]), Some(Item::Commit("a1".into())));
        assert_eq!(item(&r[3]), None);
        assert_eq!(section_of(&r, 9), Some(Section::Commits));
        assert_eq!(section_of(&r, 4), Some(Section::Untracked));
        assert_eq!(section_of(&r, 1), None);
    }
}
