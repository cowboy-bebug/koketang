use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::state::Group;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Open,
    Started,
    Done,
}

pub const STAGES: [Stage; 3] = [Stage::Open, Stage::Started, Stage::Done];

impl Stage {
    pub fn word(self) -> &'static str {
        match self {
            Stage::Open => "Open",
            Stage::Started => "Started",
            Stage::Done => "Done",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Todo {
    pub id: Uuid,
    pub text: String,
    pub group: Group,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub created_at: i64,
    pub stage: Stage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_at: Option<i64>,
}

impl Todo {
    pub fn new(text: &str, group: Group, from: Option<String>, now: i64) -> Todo {
        Todo {
            id: Uuid::new_v4(),
            text: text.trim().to_string(),
            group,
            from,
            created_at: now,
            stage: Stage::Open,
            session: None,
            done_at: None,
        }
    }

    pub fn title(&self) -> &str {
        title(&self.text)
    }

    pub fn body(&self) -> &str {
        self.text
            .split_once('\n')
            .map_or("", |(_, rest)| rest.trim())
    }
}

pub fn title(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

pub fn session_name(text: &str, max: usize) -> String {
    let mut out = String::new();
    for word in title(text).split_whitespace() {
        let len = out.chars().count() + word.chars().count() + usize::from(!out.is_empty());
        if len > max {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        title(text).chars().take(max).collect()
    } else {
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Add(Todo),
    Edit(Uuid, String),
    ToggleDone(Uuid, i64),
    Delete(Uuid),
    Move(Uuid, isize),
    Start(Uuid, Uuid),
    Abort(Uuid),
    Finish(Uuid, i64),
}

impl Op {
    pub fn apply(&self, todos: &mut Vec<Todo>) -> bool {
        let find = |todos: &mut Vec<Todo>, id: Uuid| todos.iter().position(|t| t.id == id);
        match self {
            Op::Add(t) => {
                todos.push(t.clone());
                true
            }
            Op::Edit(id, text) => match find(todos, *id) {
                Some(i) if !text.trim().is_empty() => {
                    todos[i].text = text.trim().to_string();
                    true
                }
                _ => false,
            },
            Op::ToggleDone(id, now) => {
                let Some(i) = find(todos, *id) else {
                    return false;
                };
                let t = &mut todos[i];
                if t.stage == Stage::Done {
                    t.stage = Stage::Open;
                    t.session = None;
                    t.done_at = None;
                } else {
                    t.stage = Stage::Done;
                    t.done_at = Some(*now);
                }
                true
            }
            Op::Delete(id) => {
                let before = todos.len();
                todos.retain(|t| t.id != *id);
                todos.len() != before
            }
            Op::Move(id, delta) => {
                let Some(i) = find(todos, *id) else {
                    return false;
                };
                let (group, stage) = (todos[i].group.clone(), todos[i].stage);
                let peers: Vec<usize> = (0..todos.len())
                    .filter(|&j| todos[j].group == group && todos[j].stage == stage)
                    .collect();
                let at = peers.iter().position(|&j| j == i).unwrap_or(0) as isize;
                let Some(&j) = usize::try_from(at + delta).ok().and_then(|k| peers.get(k)) else {
                    return false;
                };
                todos.swap(i, j);
                true
            }
            Op::Start(id, session) => match find(todos, *id) {
                Some(i) => {
                    let t = &mut todos[i];
                    t.stage = Stage::Started;
                    t.session = Some(*session);
                    t.done_at = None;
                    true
                }
                None => false,
            },
            Op::Abort(session) => {
                let mut changed = false;
                for t in todos.iter_mut().filter(|t| t.session == Some(*session)) {
                    t.stage = Stage::Open;
                    t.session = None;
                    changed = true;
                }
                changed
            }
            Op::Finish(session, now) => {
                let mut changed = false;
                for t in todos
                    .iter_mut()
                    .filter(|t| t.session == Some(*session) && t.stage == Stage::Started)
                {
                    t.stage = Stage::Done;
                    t.done_at = Some(*now);
                    changed = true;
                }
                changed
            }
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    todos: Vec<Todo>,
}

pub fn load(path: &Path) -> Result<Vec<Todo>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let file: File =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(file.todos)
}

fn save(path: &Path, todos: &[Todo]) -> Result<()> {
    let tmp = sibling(path, "tmp");
    let file = File {
        todos: todos.to_vec(),
    };
    std::fs::write(&tmp, serde_json::to_vec_pretty(&file)?)
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("saving {}", path.display()))
}

fn sibling(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(format!(".{ext}"));
    PathBuf::from(s)
}

// The capture popup runs as its own process, so every write rereads the file
// under a lock instead of saving a copy that might be stale.
pub fn update(path: &Path, op: &Op) -> Result<Vec<Todo>> {
    let lock_path = sibling(path, "lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("opening {}", lock_path.display()))?;
    lock.lock().context("locking the todo list")?;
    let mut todos = load(path)?;
    if op.apply(&mut todos) {
        save(path, &todos)?;
    }
    Ok(todos)
}

pub fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn editor_command(file: &Path) -> Command {
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| "vi".into());
    let mut c = Command::new("/bin/sh");
    c.arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("sh")
        .arg(file);
    c
}

pub fn draft_path(dir: &Path) -> PathBuf {
    dir.join(format!(
        "todo-{}.md",
        crate::slug::short_id(&Uuid::new_v4())
    ))
}

pub fn read_draft(file: &Path) -> Result<String> {
    let text =
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let _ = std::fs::remove_file(file);
    Ok(text.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj(p: &str) -> Group {
        Group::Project(PathBuf::from(p))
    }

    fn todo(text: &str, group: Group) -> Todo {
        Todo::new(text, group, None, 100)
    }

    #[test]
    fn title_is_first_non_empty_line_and_body_the_rest() {
        let t = todo(
            "\n  fix the poller \nit races\n\nkill-server",
            Group::Global,
        );
        assert_eq!(t.title(), "fix the poller");
        assert_eq!(t.body(), "it races\n\nkill-server");
        assert_eq!(todo("one line", Group::Global).body(), "");
    }

    #[test]
    fn session_name_keeps_whole_words_under_the_limit() {
        assert_eq!(
            session_name("retry list-sessions when the poller races", 30),
            "retry list-sessions when the"
        );
        assert_eq!(session_name("short\nbody", 30), "short");
        assert_eq!(session_name("abcdefghij", 4), "abcd");
    }

    #[test]
    fn done_toggles_back_to_open_and_drops_the_session() {
        let mut list = vec![todo("a", Group::Global)];
        let id = list[0].id;
        let s = Uuid::new_v4();
        assert!(Op::Start(id, s).apply(&mut list));
        assert!(Op::ToggleDone(id, 5).apply(&mut list));
        assert_eq!((list[0].stage, list[0].done_at), (Stage::Done, Some(5)));
        assert!(Op::ToggleDone(id, 6).apply(&mut list));
        assert_eq!(
            (list[0].stage, list[0].session, list[0].done_at),
            (Stage::Open, None, None)
        );
    }

    #[test]
    fn killing_a_session_finishes_its_todos_and_a_failed_start_reopens_them() {
        let mut list = vec![todo("a", Group::Global), todo("b", Group::Global)];
        let (a, b) = (list[0].id, list[1].id);
        let (s1, s2) = (Uuid::new_v4(), Uuid::new_v4());
        Op::Start(a, s1).apply(&mut list);
        Op::Start(b, s2).apply(&mut list);
        assert!(Op::Finish(s1, 9).apply(&mut list));
        assert_eq!(list[0].stage, Stage::Done);
        assert_eq!(list[1].stage, Stage::Started);
        assert!(Op::Abort(s2).apply(&mut list));
        assert_eq!((list[1].stage, list[1].session), (Stage::Open, None));
        assert!(!Op::Finish(s2, 9).apply(&mut list));
    }

    #[test]
    fn move_swaps_with_the_next_todo_in_the_same_project_and_stage() {
        let mut list = vec![
            todo("a", proj("/r/x")),
            todo("other", proj("/r/y")),
            todo("b", proj("/r/x")),
            todo("c", proj("/r/x")),
        ];
        let a = list[0].id;
        Op::ToggleDone(list[3].id, 1).apply(&mut list);
        assert!(Op::Move(a, 1).apply(&mut list));
        let texts: Vec<&str> = list.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["b", "other", "a", "c"]);
        assert!(!Op::Move(a, 1).apply(&mut list));
        assert!(!Op::Move(list[0].id, -1).apply(&mut list));
    }

    #[test]
    fn empty_edits_are_ignored() {
        let mut list = vec![todo("a", Group::Global)];
        let id = list[0].id;
        assert!(!Op::Edit(id, "  ".into()).apply(&mut list));
        assert!(Op::Edit(id, " b \n".into()).apply(&mut list));
        assert_eq!(list[0].text, "b");
    }

    #[test]
    fn update_rereads_the_file_so_concurrent_adds_survive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("todos.json");
        assert!(load(&path).unwrap().is_empty());
        let first = todo("first", Group::Global);
        update(&path, &Op::Add(first.clone())).unwrap();
        let second = todo("second", proj("/r/x"));
        let list = update(&path, &Op::Add(second.clone())).unwrap();
        assert_eq!(list, vec![first.clone(), second]);
        let list = update(&path, &Op::Delete(first.id)).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(load(&path).unwrap(), list);
    }
}
