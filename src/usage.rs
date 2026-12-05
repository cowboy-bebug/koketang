use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::status::valid_id;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub used_pct: u8,
    pub resets_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub model: Option<String>,
    pub context_pct: Option<u8>,
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    pub at: i64,
}

pub fn current<'a>(
    usages: impl IntoIterator<Item = &'a Usage>,
    now: i64,
) -> (Option<Limit>, Option<Limit>) {
    let usages: Vec<&Usage> = usages.into_iter().collect();
    let pick = |get: fn(&Usage) -> &Option<Limit>| {
        usages
            .iter()
            .filter_map(|u| get(u).as_ref())
            .filter(|l| l.resets_at > now)
            .max_by_key(|l| (l.resets_at, l.used_pct))
            .cloned()
    };
    (pick(|u| &u.five_hour), pick(|u| &u.seven_day))
}

fn path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.usage.json"))
}

fn pct(v: &serde_json::Value) -> Option<u8> {
    v.as_f64().map(|p| p.clamp(0.0, 100.0).round() as u8)
}

fn limit(v: &serde_json::Value) -> Option<Limit> {
    Some(Limit {
        used_pct: pct(&v["used_percentage"])?,
        resets_at: v["resets_at"].as_i64()?,
    })
}

pub fn record(dir: &Path, id: &str, payload: &str, now: i64) -> Result<()> {
    if !valid_id(id) {
        anyhow::bail!("invalid session id");
    }
    let v: serde_json::Value = serde_json::from_str(payload)?;
    let usage = Usage {
        model: v["model"]["display_name"].as_str().map(String::from),
        context_pct: pct(&v["context_window"]["used_percentage"]),
        five_hour: limit(&v["rate_limits"]["five_hour"]),
        seven_day: limit(&v["rate_limits"]["seven_day"]),
        at: now,
    };
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{id}.usage.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(&usage)?)?;
    std::fs::rename(&tmp, path(dir, id))?;
    Ok(())
}

pub fn read(dir: &Path, id: &str) -> Option<Usage> {
    if !valid_id(id) {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(path(dir, id)).ok()?).ok()
}

pub fn remove(dir: &Path, id: &str) {
    if valid_id(id) {
        let _ = std::fs::remove_file(path(dir, id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> String {
        serde_json::json!({
            "session_id": "a",
            "model": { "id": "claude-opus-5-5", "display_name": "Opus 5.5" },
            "context_window": { "used_percentage": 6, "remaining_percentage": 94 },
            "rate_limits": {
                "five_hour": { "used_percentage": 4, "resets_at": 1000 },
                "seven_day": { "used_percentage": 12.4, "resets_at": 2000 },
            },
        })
        .to_string()
    }

    #[test]
    fn records_model_context_and_limits() {
        let d = tempfile::tempdir().unwrap();
        record(d.path(), "kkt", &payload(), 50).unwrap();
        assert_eq!(
            read(d.path(), "kkt"),
            Some(Usage {
                model: Some("Opus 5.5".into()),
                context_pct: Some(6),
                five_hour: Some(Limit {
                    used_pct: 4,
                    resets_at: 1000
                }),
                seven_day: Some(Limit {
                    used_pct: 12,
                    resets_at: 2000
                }),
                at: 50,
            })
        );
    }

    #[test]
    fn current_limits_ignore_missing_stale_and_expired_reports() {
        let lim = |used_pct, resets_at| {
            Some(Limit {
                used_pct,
                resets_at,
            })
        };
        let u = |five, week, at| Usage {
            model: None,
            context_pct: None,
            five_hour: five,
            seven_day: week,
            at,
        };
        let all = [
            u(lim(4, 500), lim(22, 900), 10),
            u(None, lim(1, 900), 30),
            u(lim(5, 500), lim(21, 900), 20),
            u(lim(90, 50), None, 40),
        ];
        assert_eq!(current(&all, 100), (lim(5, 500), lim(22, 900)));
        assert_eq!(current(&all[1..2], 100), (None, lim(1, 900)));
        assert_eq!(current(&[], 100), (None, None));
    }

    #[test]
    fn missing_fields_are_none() {
        let d = tempfile::tempdir().unwrap();
        record(
            d.path(),
            "kkt",
            r#"{"model":{"display_name":"Sonnet 5.5"}}"#,
            7,
        )
        .unwrap();
        let u = read(d.path(), "kkt").unwrap();
        assert_eq!(u.model.as_deref(), Some("Sonnet 5.5"));
        assert_eq!(
            (u.context_pct, u.five_hour, u.seven_day),
            (None, None, None)
        );
    }

    #[test]
    fn bad_input_records_nothing() {
        let d = tempfile::tempdir().unwrap();
        assert!(record(d.path(), "../x", &payload(), 1).is_err());
        assert!(record(d.path(), "kkt", "nope", 1).is_err());
        assert_eq!(read(d.path(), "kkt"), None);
        record(d.path(), "kkt", &payload(), 1).unwrap();
        remove(d.path(), "kkt");
        assert_eq!(read(d.path(), "kkt"), None);
    }
}
