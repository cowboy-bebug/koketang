use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::state::{Group, Session};
use crate::status::Status;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Killed {
    pub id: Uuid,
    pub name: String,
    pub group: Group,
    pub branch: Option<String>,
    pub branch_kept: bool,
    pub created_at: i64,
    pub killed_at: i64,
    pub cost: Option<f64>,
    pub conversations: Vec<String>,
}

pub fn record(
    s: &Session,
    status: Option<&Status>,
    cost: Option<f64>,
    branch_kept: bool,
    now: i64,
) -> Killed {
    let mut conversations = vec![s.id.to_string()];
    let later = status
        .into_iter()
        .flat_map(|st| st.conversations.iter().chain(st.resume_id.as_ref()));
    for c in later {
        if !conversations.contains(c) {
            conversations.push(c.clone());
        }
    }
    Killed {
        id: s.id,
        name: s.name.clone(),
        group: s.group.clone(),
        branch: s.branch.clone(),
        branch_kept,
        created_at: s.created_at,
        killed_at: now,
        cost,
        conversations,
    }
}

pub fn record_from_disk(status_dir: &Path, s: &Session, branch_kept: bool, now: i64) -> Killed {
    let id = s.id.to_string();
    let status = crate::status::read(status_dir, &id);
    let cost = crate::cost::total(status_dir, &id);
    record(s, status.as_ref(), cost, branch_kept, now)
}

pub fn append(path: &Path, k: &Killed) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(f, "{}", serde_json::to_string(k)?)?;
    Ok(())
}

pub fn remove(path: &Path, id: Uuid) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let target = id.to_string();
    let kept: String = text
        .lines()
        .filter(|l| {
            serde_json::from_str::<serde_json::Value>(l)
                .map_or(true, |v| v["id"].as_str() != Some(target.as_str()))
        })
        .map(|l| format!("{l}\n"))
        .collect();
    let tmp = path.with_extension(format!("jsonl.{}.tmp", std::process::id()));
    std::fs::write(&tmp, kept)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load(path: &Path) -> Vec<Killed> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Activity;

    fn session() -> Session {
        Session {
            id: Uuid::new_v4(),
            name: "permissions".into(),
            group: Group::Project("/r/ezyvet".into()),
            branch: Some("whisper/el/permissions".into()),
            base: Some("origin/master".into()),
            worktree: Some("/w/permissions".into()),
            created_at: 100,
            paused: false,
        }
    }

    fn status(conversations: &[&str], resume: Option<&str>) -> Status {
        Status {
            activity: Activity::Idle,
            at: 150,
            detail: None,
            pending_tool: None,
            last_message: Some("A permission group is a role.".into()),
            prompted: true,
            resume_id: resume.map(String::from),
            conversations: conversations.iter().map(|c| c.to_string()).collect(),
        }
    }

    #[test]
    fn record_keeps_what_the_history_shows() {
        let s = session();
        let k = record(
            &s,
            Some(&status(&["c1", "c2"], Some("c2"))),
            Some(0.52),
            true,
            200,
        );
        assert_eq!(k.id, s.id);
        assert_eq!(k.name, "permissions");
        assert_eq!(k.group, s.group);
        assert_eq!(k.branch.as_deref(), Some("whisper/el/permissions"));
        assert!(k.branch_kept);
        assert_eq!((k.created_at, k.killed_at), (100, 200));
        assert_eq!(k.cost, Some(0.52));
        assert_eq!(
            k.conversations,
            [s.id.to_string(), "c1".into(), "c2".into()]
        );
    }

    #[test]
    fn record_falls_back_to_the_latest_conversation() {
        let s = session();
        let k = record(&s, Some(&status(&[], Some("late"))), None, false, 200);
        assert_eq!(k.conversations, [s.id.to_string(), "late".into()]);
        let k = record(&s, None, None, false, 200);
        assert_eq!(k.conversations, [s.id.to_string()]);
    }

    #[test]
    fn record_from_disk_reads_the_status_and_cost_files() {
        let d = tempfile::tempdir().unwrap();
        let s = session();
        let id = s.id.to_string();
        crate::status::write(d.path(), &id, &status(&["c1", "c2"], Some("c2"))).unwrap();
        let payload = |usd: f64| format!(r#"{{"cost":{{"total_cost_usd":{usd}}}}}"#);
        crate::cost::record(d.path(), &id, "r1", &payload(0.0)).unwrap();
        crate::cost::record(d.path(), &id, "r1", &payload(2.5)).unwrap();
        let k = record_from_disk(d.path(), &s, true, 200);
        assert_eq!(k.conversations, [id.clone(), "c1".into(), "c2".into()]);
        assert_eq!(k.cost, Some(2.5));
        let none = record_from_disk(tempfile::tempdir().unwrap().path(), &s, false, 200);
        assert_eq!(none.cost, None);
        assert_eq!(none.conversations, [id]);
    }

    #[test]
    fn remove_drops_one_record_and_keeps_every_other_line() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("history.jsonl");
        let a = record(&session(), None, Some(1.0), false, 10);
        let b = record(&session(), None, None, true, 20);
        append(&path, &a).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(f, "not json").unwrap();
        append(&path, &b).unwrap();
        remove(&path, a.id).unwrap();
        assert_eq!(load(&path), std::slice::from_ref(&b));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("not json\n"), "{text}");
        remove(&path, a.id).unwrap();
        assert_eq!(load(&path), [b]);
        remove(&d.path().join("missing.jsonl"), a.id).unwrap();
    }

    #[test]
    fn append_and_load_round_trip_and_skip_bad_lines() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("nested").join("history.jsonl");
        assert!(load(&path).is_empty());
        let a = record(&session(), None, Some(1.0), false, 10);
        let b = record(&session(), None, None, true, 20);
        append(&path, &a).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(f, "not json").unwrap();
        append(&path, &b).unwrap();
        assert_eq!(load(&path), [a, b]);
    }
}
