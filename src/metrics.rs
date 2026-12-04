use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::status::Activity;
use crate::usage::Limit;

const VERSION: u8 = 1;
pub const KEEP_DAYS: i64 = 90;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Event {
    Status {
        t: i64,
        id: String,
        activity: Activity,
    },
    Cost {
        t: i64,
        id: String,
        usd: f64,
    },
    Limits {
        t: i64,
        five_hour: Option<Limit>,
        seven_day: Option<Limit>,
    },
    Paused {
        t: i64,
        id: String,
    },
    Killed {
        t: i64,
        id: String,
    },
}

#[derive(Serialize, Deserialize)]
struct Line {
    v: u8,
    #[serde(flatten)]
    event: Event,
}

impl Event {
    pub fn t(&self) -> i64 {
        match self {
            Event::Status { t, .. }
            | Event::Cost { t, .. }
            | Event::Limits { t, .. }
            | Event::Paused { t, .. }
            | Event::Killed { t, .. } => *t,
        }
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("metrics.jsonl")
}

pub fn enabled() -> bool {
    std::env::var("KANINABE_METRICS").map_or(true, |v| v != "0")
}

pub fn append(dir: &Path, event: &Event) -> std::io::Result<()> {
    use std::io::Write;
    let mut line = serde_json::to_string(&Line {
        v: VERSION,
        event: event.clone(),
    })?;
    line.push('\n');
    std::fs::create_dir_all(dir)?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path(dir))?
        .write_all(line.as_bytes())
}

fn parse(line: &str) -> Option<Event> {
    serde_json::from_str::<Line>(line)
        .ok()
        .filter(|l| l.v == VERSION)
        .map(|l| l.event)
}

pub fn load(dir: &Path, since: i64) -> Vec<Event> {
    std::fs::read_to_string(path(dir))
        .unwrap_or_default()
        .lines()
        .filter_map(parse)
        .filter(|e| e.t() >= since)
        .collect()
}

pub fn prune(dir: &Path, now: i64) -> std::io::Result<()> {
    let p = path(dir);
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let since = now - KEEP_DAYS * 86_400;
    let kept: String = text
        .lines()
        .filter(|l| parse(l).is_some_and(|e| e.t() >= since))
        .map(|l| format!("{l}\n"))
        .collect();
    if kept.len() == text.len() {
        return Ok(());
    }
    let tmp = dir.join(format!(".metrics.{}.tmp", std::process::id()));
    std::fs::write(&tmp, kept)?;
    std::fs::rename(&tmp, &p)
}

pub fn status_changed(prev: Option<&Activity>, next: &Activity) -> bool {
    prev != Some(next)
}

pub fn limits_changed(prev: Option<&crate::usage::Usage>, next: &crate::usage::Usage) -> bool {
    let pcts = |u: &crate::usage::Usage| {
        (
            u.five_hour.as_ref().map(|l| l.used_pct),
            u.seven_day.as_ref().map(|l| l.used_pct),
        )
    };
    let now = pcts(next);
    now != (None, None) && prev.map(pcts) != Some(now)
}

pub fn record_hook(dir: &Path, stdin: &str, now: i64, id_override: Option<&str>, log: bool) {
    let Some((id, prev, next)) = crate::status::run_hook(dir, stdin, now, id_override) else {
        return;
    };
    if log && status_changed(prev.as_ref(), &next) {
        let _ = append(
            dir,
            &Event::Status {
                t: now,
                id,
                activity: next,
            },
        );
    }
}

pub fn record_statusline(dir: &Path, id: &str, run: &str, payload: &str, now: i64, log: bool) {
    let cost_before = crate::cost::total(dir, id);
    let usage_before = crate::usage::read(dir, id);
    let _ = crate::cost::record(dir, id, run, payload);
    let _ = crate::usage::record(dir, id, payload, now);
    if !log {
        return;
    }
    let cost_after = crate::cost::total(dir, id);
    if let Some(usd) = cost_after
        && cost_after != cost_before
    {
        let _ = append(
            dir,
            &Event::Cost {
                t: now,
                id: id.to_string(),
                usd,
            },
        );
    }
    if let Some(u) = crate::usage::read(dir, id)
        && limits_changed(usage_before.as_ref(), &u)
    {
        let _ = append(
            dir,
            &Event::Limits {
                t: now,
                five_hour: u.five_hour,
                seven_day: u.seven_day,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn status(t: i64, activity: Activity) -> Event {
        Event::Status {
            t,
            id: "s1".into(),
            activity,
        }
    }

    #[test]
    fn events_round_trip_with_a_version() {
        let d = tempfile::tempdir().unwrap();
        let events = [
            status(10, Activity::Running),
            Event::Cost {
                t: 11,
                id: "s1".into(),
                usd: 0.5,
            },
            Event::Limits {
                t: 12,
                five_hour: Some(Limit {
                    used_pct: 30,
                    resets_at: 100,
                }),
                seven_day: None,
            },
            Event::Paused {
                t: 13,
                id: "s1".into(),
            },
            Event::Killed {
                t: 14,
                id: "s1".into(),
            },
        ];
        for e in &events {
            append(d.path(), e).unwrap();
        }
        let text = std::fs::read_to_string(path(d.path())).unwrap();
        assert!(
            text.lines()
                .next()
                .unwrap()
                .starts_with(r#"{"v":1,"kind":"status""#),
            "{text}"
        );
        assert_eq!(load(d.path(), 0), events);
        assert_eq!(load(d.path(), 12).len(), 3);
        assert_eq!(events[3].t(), 13);
    }

    #[test]
    fn load_skips_damaged_and_future_lines() {
        let d = tempfile::tempdir().unwrap();
        assert!(load(d.path(), 0).is_empty());
        append(d.path(), &status(1, Activity::Idle)).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(path(d.path()))
            .unwrap();
        writeln!(f, "{{\"v\":1,\"kind\":\"sta").unwrap();
        writeln!(
            f,
            r#"{{"v":2,"kind":"status","t":2,"id":"s1","activity":"Idle"}}"#
        )
        .unwrap();
        writeln!(f, r#"{{"v":1,"kind":"someday","t":3}}"#).unwrap();
        append(d.path(), &status(4, Activity::Running)).unwrap();
        assert_eq!(
            load(d.path(), 0),
            [status(1, Activity::Idle), status(4, Activity::Running)]
        );
    }

    #[test]
    fn prune_drops_events_older_than_ninety_days() {
        let d = tempfile::tempdir().unwrap();
        prune(d.path(), 1_000).unwrap();
        let day = 86_400;
        let now = 200 * day;
        append(d.path(), &status(now - 91 * day, Activity::Idle)).unwrap();
        append(d.path(), &status(now - 89 * day, Activity::Running)).unwrap();
        prune(d.path(), now).unwrap();
        assert_eq!(
            load(d.path(), 0),
            [status(now - 89 * day, Activity::Running)]
        );
    }

    #[test]
    fn the_hook_logs_activity_changes_only() {
        let d = tempfile::tempdir().unwrap();
        let prompt = r#"{"session_id":"s1","hook_event_name":"UserPromptSubmit","prompt":"hi"}"#;
        let stop = r#"{"session_id":"s1","hook_event_name":"Stop","last_assistant_message":"ok"}"#;
        record_hook(d.path(), prompt, 10, None, true);
        record_hook(d.path(), prompt, 11, None, true);
        record_hook(d.path(), stop, 12, None, true);
        assert_eq!(
            load(d.path(), 0),
            [status(10, Activity::Running), status(12, Activity::Idle)]
        );
        assert!(crate::status::read(d.path(), "s1").is_some());
        let off = tempfile::tempdir().unwrap();
        record_hook(off.path(), prompt, 10, None, false);
        assert!(crate::status::read(off.path(), "s1").is_some());
        assert!(!path(off.path()).exists());
    }

    #[test]
    fn the_statusline_logs_cost_and_limit_changes_only() {
        let d = tempfile::tempdir().unwrap();
        let payload = |usd: f64, week: u8| {
            format!(
                r#"{{"cost":{{"total_cost_usd":{usd}}},"rate_limits":{{"five_hour":{{"used_percentage":10,"resets_at":100}},"seven_day":{{"used_percentage":{week},"resets_at":200}}}}}}"#
            )
        };
        record_statusline(d.path(), "s1", "r1", &payload(1.0, 40), 10, true);
        record_statusline(d.path(), "s1", "r1", &payload(1.0, 40), 11, true);
        record_statusline(d.path(), "s1", "r1", &payload(1.5, 40), 12, true);
        record_statusline(d.path(), "s1", "r1", &payload(1.5, 41), 13, true);
        let limits = |t: i64, week: u8| Event::Limits {
            t,
            five_hour: Some(Limit {
                used_pct: 10,
                resets_at: 100,
            }),
            seven_day: Some(Limit {
                used_pct: week,
                resets_at: 200,
            }),
        };
        let cost = |t: i64, usd: f64| Event::Cost {
            t,
            id: "s1".into(),
            usd,
        };
        assert_eq!(
            load(d.path(), 0),
            [cost(10, 0.0), limits(10, 40), cost(12, 0.5), limits(13, 41)]
        );
        let off = tempfile::tempdir().unwrap();
        record_statusline(off.path(), "s1", "r1", &payload(1.0, 40), 10, false);
        assert!(crate::cost::total(off.path(), "s1").is_some());
        assert!(!path(off.path()).exists());
    }

    #[test]
    fn only_changes_are_worth_a_line() {
        assert!(status_changed(None, &Activity::Idle));
        assert!(status_changed(Some(&Activity::Idle), &Activity::Running));
        assert!(!status_changed(
            Some(&Activity::Running),
            &Activity::Running
        ));
        let usage = |five: Option<u8>, week: Option<u8>| crate::usage::Usage {
            model: None,
            context_pct: None,
            five_hour: five.map(|p| Limit {
                used_pct: p,
                resets_at: 1,
            }),
            seven_day: week.map(|p| Limit {
                used_pct: p,
                resets_at: 2,
            }),
            at: 0,
        };
        assert!(limits_changed(None, &usage(Some(1), None)));
        assert!(!limits_changed(None, &usage(None, None)));
        assert!(!limits_changed(
            Some(&usage(Some(5), Some(9))),
            &usage(Some(5), Some(9))
        ));
        assert!(limits_changed(
            Some(&usage(Some(5), Some(9))),
            &usage(Some(6), Some(9))
        ));
    }
}
