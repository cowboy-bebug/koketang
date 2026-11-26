use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::status::valid_id;

#[derive(Deserialize)]
struct Payload {
	session_id: String,
	cost: Cost,
}

#[derive(Deserialize)]
struct Cost {
	total_cost_usd: f64,
}

fn path(dir: &Path, id: &str) -> PathBuf {
	dir.join(format!("{id}.cost.json"))
}

fn read(dir: &Path, id: &str) -> HashMap<String, f64> {
	std::fs::read_to_string(path(dir, id))
		.ok()
		.and_then(|t| serde_json::from_str(&t).ok())
		.unwrap_or_default()
}

pub fn record(dir: &Path, id: &str, payload: &str) -> Result<()> {
	if !valid_id(id) {
		anyhow::bail!("invalid session id");
	}
	let p: Payload = serde_json::from_str(payload).context("parsing status line input")?;
	let mut costs = read(dir, id);
	let entry = costs.entry(p.session_id).or_insert(0.0);
	if p.cost.total_cost_usd <= *entry {
		return Ok(());
	}
	*entry = p.cost.total_cost_usd;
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
	(!costs.is_empty()).then(|| costs.values().sum())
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
	fn record_keeps_max_per_conversation() {
		let d = tempfile::tempdir().unwrap();
		record(d.path(), "kn", &payload("a", 0.5)).unwrap();
		record(d.path(), "kn", &payload("a", 0.2)).unwrap();
		assert_eq!(total(d.path(), "kn"), Some(0.5));
		record(d.path(), "kn", &payload("a", 0.75)).unwrap();
		assert_eq!(total(d.path(), "kn"), Some(0.75));
	}

	#[test]
	fn record_sums_conversations() {
		let d = tempfile::tempdir().unwrap();
		record(d.path(), "kn", &payload("a", 0.5)).unwrap();
		record(d.path(), "kn", &payload("b", 0.25)).unwrap();
		assert_eq!(total(d.path(), "kn"), Some(0.75));
	}

	#[test]
	fn record_ignores_bad_input() {
		let d = tempfile::tempdir().unwrap();
		assert!(record(d.path(), "../x", &payload("a", 1.0)).is_err());
		let _ = record(d.path(), "kn", "not json");
		let _ = record(d.path(), "kn", r#"{"session_id":"a"}"#);
		assert_eq!(total(d.path(), "kn"), None);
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
