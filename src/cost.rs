use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::status::valid_id;

#[derive(Deserialize)]
struct Payload {
    cost: Cost,
}

#[derive(Deserialize)]
struct Cost {
    total_cost_usd: f64,
}

fn path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.cost.json"))
}

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Run {
    first: f64,
    max: f64,
}

fn read(dir: &Path, id: &str) -> HashMap<String, Run> {
    std::fs::read_to_string(path(dir, id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn record(dir: &Path, id: &str, run: &str, payload: &str) -> Result<()> {
    if !valid_id(id) {
        anyhow::bail!("invalid session id");
    }
    let p: Payload = serde_json::from_str(payload).context("parsing status line input")?;
    let usd = p.cost.total_cost_usd;
    let mut costs = read(dir, id);
    match costs.get_mut(run) {
        Some(r) if usd <= r.max => return Ok(()),
        Some(r) => r.max = usd,
        None => {
            costs.insert(
                run.to_string(),
                Run {
                    first: usd,
                    max: usd,
                },
            );
        }
    }
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{id}.cost.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(&costs)?)?;
    std::fs::rename(&tmp, path(dir, id))?;
    Ok(())
}

pub fn total(dir: &Path, id: &str) -> Option<f64> {
    if !valid_id(id) {
        return None;
    }
    let costs = read(dir, id);
    (!costs.is_empty()).then(|| costs.values().map(|r| r.max - r.first).sum())
}

const SPENT: &str = "spent.json";

static SPENT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Serialize, Deserialize, Default)]
struct Spent {
    usd: f64,
}

pub fn spent(dir: &Path) -> f64 {
    std::fs::read_to_string(dir.join(SPENT))
        .ok()
        .and_then(|t| serde_json::from_str::<Spent>(&t).ok())
        .map_or(0.0, |s| s.usd)
}

pub fn retire(dir: &Path, id: &str) -> Result<()> {
    let _guard = SPENT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = total(dir, id) {
        let usd = spent(dir) + t;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".spent.{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(&Spent { usd })?)?;
        std::fs::rename(&tmp, dir.join(SPENT))?;
    }
    remove(dir, id);
    Ok(())
}

pub fn remove(dir: &Path, id: &str) {
    if valid_id(id) {
        let _ = std::fs::remove_file(path(dir, id));
    }
}

pub fn user_statusline(project: &Path, config_dir: &Path) -> Option<String> {
    [
        project.join(".claude/settings.local.json"),
        project.join(".claude/settings.json"),
        config_dir.join("settings.json"),
    ]
    .iter()
    .find_map(|p| {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
        v["statusLine"]["command"].as_str().map(String::from)
    })
}

pub fn format(usd: f64) -> String {
    if usd >= 99.995 {
        format!("${usd:.0}")
    } else {
        format!("${usd:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(session: &str, usd: f64) -> String {
        serde_json::json!({
            "session_id": session,
            "cost": { "total_cost_usd": usd },
        })
        .to_string()
    }

    #[test]
    fn retiring_a_session_keeps_its_spend_in_the_running_total() {
        let d = tempfile::tempdir().unwrap();
        record(d.path(), "kkt", "r1", &payload("a", 0.0)).unwrap();
        record(d.path(), "kkt", "r1", &payload("a", 1.5)).unwrap();
        record(d.path(), "kkt2", "r1", &payload("a", 0.0)).unwrap();
        record(d.path(), "kkt2", "r1", &payload("a", 0.5)).unwrap();
        assert_eq!(spent(d.path()), 0.0);
        retire(d.path(), "kkt").unwrap();
        assert_eq!(total(d.path(), "kkt"), None);
        assert_eq!(spent(d.path()), 1.5);
        retire(d.path(), "kkt2").unwrap();
        retire(d.path(), "never-ran").unwrap();
        assert_eq!(spent(d.path()), 2.0);
    }

    #[test]
    fn a_run_counts_its_highest_total_across_clear() {
        let d = tempfile::tempdir().unwrap();
        record(d.path(), "kkt", "r1", &payload("a", 0.0)).unwrap();
        record(d.path(), "kkt", "r1", &payload("a", 0.22)).unwrap();
        record(d.path(), "kkt", "r1", &payload("b", 0.23)).unwrap();
        record(d.path(), "kkt", "r1", &payload("b", 0.1)).unwrap();
        assert_eq!(total(d.path(), "kkt"), Some(0.23));
    }

    #[test]
    fn a_resumed_run_adds_only_new_spend() {
        let d = tempfile::tempdir().unwrap();
        record(d.path(), "kkt", "r1", &payload("a", 0.0)).unwrap();
        record(d.path(), "kkt", "r1", &payload("a", 0.25)).unwrap();
        record(d.path(), "kkt", "r2", &payload("a", 0.25)).unwrap();
        record(d.path(), "kkt", "r2", &payload("a", 0.5)).unwrap();
        assert_eq!(total(d.path(), "kkt"), Some(0.5));
    }

    #[test]
    fn record_ignores_bad_input() {
        let d = tempfile::tempdir().unwrap();
        assert!(record(d.path(), "../x", "r", &payload("a", 1.0)).is_err());
        let _ = record(d.path(), "kkt", "r", "not json");
        let _ = record(d.path(), "kkt", "r", r#"{"session_id":"a"}"#);
        assert_eq!(total(d.path(), "kkt"), None);
        assert_eq!(total(d.path(), "missing"), None);
    }

    #[test]
    fn user_statusline_precedence() {
        let d = tempfile::tempdir().unwrap();
        let project = d.path().join("p");
        let config = d.path().join("c");
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        let write = |p: &Path, cmd: &str| {
            let v = serde_json::json!({ "statusLine": { "type": "command", "command": cmd } });
            std::fs::write(p, v.to_string()).unwrap();
        };
        assert_eq!(user_statusline(&project, &config), None);
        write(&config.join("settings.json"), "user");
        assert_eq!(user_statusline(&project, &config).as_deref(), Some("user"));
        std::fs::write(project.join(".claude/settings.json"), "{}").unwrap();
        assert_eq!(user_statusline(&project, &config).as_deref(), Some("user"));
        write(&project.join(".claude/settings.json"), "project");
        assert_eq!(
            user_statusline(&project, &config).as_deref(),
            Some("project")
        );
        write(&project.join(".claude/settings.local.json"), "local");
        assert_eq!(user_statusline(&project, &config).as_deref(), Some("local"));
    }

    #[test]
    fn format_cost_rounds() {
        assert_eq!(format(0.0), "$0.00");
        assert_eq!(format(0.4249), "$0.42");
        assert_eq!(format(12.345), "$12.35");
        assert_eq!(format(99.994), "$99.99");
        assert_eq!(format(123.6), "$124");
    }
}
