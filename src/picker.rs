use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SKIP: [&str; 7] = [
    "node_modules",
    "target",
    "Library",
    "Applications",
    "Movies",
    "Music",
    "Pictures",
];
const CLOUD: [&str; 4] = ["OneDrive", "Dropbox", "Google Drive", "iCloud"];

fn skipped(name: &str) -> bool {
    name.starts_with('.')
        || SKIP.contains(&name)
        || CLOUD.iter().any(|c| name.starts_with(c))
        || name.ends_with(".photoslibrary")
}

pub fn scan(home: &Path, max_depth: usize, budget: Duration) -> Vec<PathBuf> {
    let deadline = Instant::now() + budget;
    let mut found = Vec::new();
    let mut queue = VecDeque::from([(home.to_path_buf(), 0)]);
    while let Some((dir, depth)) = queue.pop_front() {
        if Instant::now() >= deadline {
            break;
        }
        let git = dir.join(".git");
        if depth > 0 && git.exists() {
            if git.is_dir() {
                found.push(dir);
            }
            continue;
        }
        if depth == max_depth {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if skipped(&name) {
                continue;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                queue.push_back((e.path(), depth + 1));
            }
        }
    }
    found.sort();
    found
}

fn boundary(c: char) -> bool {
    matches!(c, '/' | '-' | '_' | '.' | ' ')
}

pub fn score(query: &str, candidate: &str) -> Option<(i64, Vec<usize>)> {
    let q: Vec<char> = query.to_lowercase().chars().collect();
    let c: Vec<char> = candidate.to_lowercase().chars().collect();
    if q.is_empty() {
        return Some((0, vec![]));
    }
    let last_segment = c.iter().rposition(|ch| *ch == '/').map_or(0, |i| i + 1);
    let mut best: Option<(i64, Vec<usize>)> = None;
    for start in (0..c.len()).filter(|&i| c[i] == q[0]) {
        let mut pos = vec![start];
        let mut at = start + 1;
        for qc in &q[1..] {
            match c[at..].iter().position(|ch| ch == qc) {
                Some(off) => {
                    pos.push(at + off);
                    at += off + 1;
                }
                None => break,
            }
        }
        if pos.len() < q.len() {
            break;
        }
        let mut s = 0i64;
        for (j, &p) in pos.iter().enumerate() {
            s += 1;
            if j > 0 && p == pos[j - 1] + 1 {
                s += 8;
            }
            if p == 0 || boundary(c[p - 1]) {
                s += 4;
            }
            if p >= last_segment {
                s += 2;
            }
        }
        s -= ((pos[pos.len() - 1] - pos[0]) / 4) as i64;
        if best.as_ref().is_none_or(|(b, _)| s > *b) {
            best = Some((s, pos));
        }
    }
    best
}

pub fn rank(query: &str, paths: &[String]) -> Vec<usize> {
    let mut scored: Vec<(i64, usize)> = paths
        .iter()
        .enumerate()
        .filter_map(|(i, p)| score(query, p).map(|(s, _)| (s, i)))
        .collect();
    if query.is_empty() {
        return scored.into_iter().map(|(_, i)| i).collect();
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(paths[a.1].len().cmp(&paths[b.1].len()))
            .then(paths[a.1].cmp(&paths[b.1]))
    });
    scored.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(root: &Path, rel: &str) {
        std::fs::create_dir_all(root.join(rel).join(".git")).unwrap();
    }

    #[test]
    fn scan_finds_repos_and_skips_noise() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        repo(h, "a");
        repo(h, "a/inner");
        repo(h, "b/c");
        repo(h, ".hidden/x");
        repo(h, "node_modules/y");
        repo(h, "Library/z");
        repo(h, "OneDrive - Work/w");
        repo(h, "Pictures/Photos Library.photoslibrary/p");
        repo(h, "p/target/t");
        repo(h, "1/2/3/4/5/6/7");
        std::fs::create_dir_all(h.join("wt")).unwrap();
        std::fs::write(h.join("wt/.git"), "gitdir: /elsewhere").unwrap();
        std::os::unix::fs::symlink(h.join("b"), h.join("b/c/loop")).unwrap();
        std::os::unix::fs::symlink(h.join("b"), h.join("link")).unwrap();
        assert_eq!(
            scan(h, 6, Duration::from_secs(5)),
            [h.join("a"), h.join("b/c")]
        );
        assert!(scan(h, 6, Duration::ZERO).is_empty());
    }

    #[test]
    fn rank_prefers_tight_matches() {
        let paths: Vec<String> = ["~/k/a/n", "~/notes/kanban-board", "~/x/kaninabe", "~/zzz"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(rank("kan", &paths), [2, 1, 0]);
        assert_eq!(rank("KAN", &paths), [2, 1, 0]);
        assert_eq!(rank("", &paths), [0, 1, 2, 3]);
    }

    #[test]
    fn score_reports_positions() {
        let (_, pos) = score("kn", "~/x/kaninabe").unwrap();
        assert_eq!(pos, [4, 6]);
        assert!(score("q", "~/x/kaninabe").is_none());
    }
}
