use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::metrics::Event;
use crate::status::Activity;
use crate::usage::Limit;

pub const SPEND_DAYS: usize = 14;
pub const LANE_SECS: i64 = 3 * 3600;
pub const LOAD_DAYS: i64 = 63;
const PROJECT_SECS: i64 = 6 * 3600;

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub from: i64,
    pub to: i64,
    pub activity: Activity,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub since: Option<i64>,
    pub spend: Vec<(Date, f64)>,
    pub weekly: Vec<(i64, f64)>,
    pub week: Option<Limit>,
    pub five: Option<Limit>,
    pub runs_out: Option<i64>,
    pub lanes: HashMap<String, Vec<Segment>>,
    pub month: Month,
}

fn date(t: i64, tz: &TimeZone) -> Option<Date> {
    jiff::Timestamp::from_second(t)
        .ok()
        .map(|ts| ts.to_zoned(tz.clone()).date())
}

pub fn spend_by_day(events: &[Event], now: i64, tz: &TimeZone) -> Vec<(Date, f64)> {
    let Some(today) = date(now, tz) else {
        return vec![];
    };
    let mut days: Vec<(Date, f64)> = (0..SPEND_DAYS as i64)
        .rev()
        .filter_map(|n| today.checked_sub(jiff::Span::new().days(n)).ok())
        .map(|d| (d, 0.0))
        .collect();
    for (d, added) in increases(events, tz) {
        if let Some(slot) = days.iter_mut().find(|(day, _)| *day == d) {
            slot.1 += added;
        }
    }
    days
}

fn increases(events: &[Event], tz: &TimeZone) -> Vec<(Date, f64)> {
    let mut last: HashMap<&str, f64> = HashMap::new();
    let mut out = Vec::new();
    for e in events {
        let Event::Cost { t, id, usd } = e else {
            continue;
        };
        let added = last
            .get(id.as_str())
            .map_or(0.0, |before| (usd - before).max(0.0));
        last.insert(id, *usd);
        if let Some(d) = date(*t, tz) {
            out.push((d, added));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Month {
    pub today: i8,
    pub days_in_month: i8,
    pub spent: f64,
    pub cumulative: Vec<(i8, f64)>,
    pub projected: f64,
    pub last_month_by_today: Option<f64>,
    pub last_month: Option<f64>,
}

pub fn month(events: &[Event], now: i64, tz: &TimeZone, since: Option<i64>) -> Month {
    let Some(today) = date(now, tz) else {
        return Month::default();
    };
    let first = today.first_of_month();
    let last_first = first
        .checked_sub(jiff::Span::new().months(1))
        .unwrap_or(first);
    let mut cumulative: Vec<(i8, f64)> = (1..=today.day()).map(|d| (d, 0.0)).collect();
    let (mut spent, mut before, mut whole) = (0.0, 0.0, 0.0);
    for (d, usd) in increases(events, tz) {
        if d >= first && d <= today {
            spent += usd;
            for slot in cumulative.iter_mut().filter(|(day, _)| *day >= d.day()) {
                slot.1 += usd;
            }
        } else if d >= last_first && d < first {
            whole += usd;
            if d.day() <= today.day() {
                before += usd;
            }
        }
    }
    let covered = since
        .and_then(|t| date(t, tz))
        .is_some_and(|d| d <= last_first);
    Month {
        today: today.day(),
        days_in_month: today.days_in_month(),
        spent,
        cumulative,
        projected: spent / f64::from(today.day()) * f64::from(today.days_in_month()),
        last_month_by_today: covered.then_some(before),
        last_month: covered.then_some(whole),
    }
}

pub fn weekly(events: &[Event]) -> (Option<Limit>, Option<Limit>, Vec<(i64, f64)>) {
    let mut five = None;
    let mut week: Option<Limit> = None;
    let mut points = Vec::new();
    for e in events {
        let Event::Limits {
            t,
            five_hour,
            seven_day,
        } = e
        else {
            continue;
        };
        if let Some(f) = five_hour
            && newer(five.as_ref(), f)
        {
            five = Some(f.clone());
        }
        let Some(w) = seven_day else {
            continue;
        };
        if !newer(week.as_ref(), w) {
            continue;
        }
        if week
            .as_ref()
            .is_some_and(|prev| prev.resets_at != w.resets_at)
        {
            points.clear();
        }
        points.push((*t, f64::from(w.used_pct)));
        week = Some(w.clone());
    }
    (five, week, points)
}

fn newer(prev: Option<&Limit>, next: &Limit) -> bool {
    prev.is_none_or(|p| (next.resets_at, next.used_pct) > (p.resets_at, p.used_pct))
}

pub fn runs_out(points: &[(i64, f64)], now: i64, resets_at: i64) -> Option<i64> {
    let recent: Vec<(f64, f64)> = points
        .iter()
        .filter(|(t, _)| *t >= now - PROJECT_SECS)
        .map(|(t, p)| (*t as f64, *p))
        .collect();
    if recent.len() < 2 {
        return None;
    }
    let n = recent.len() as f64;
    let mx = recent.iter().map(|p| p.0).sum::<f64>() / n;
    let my = recent.iter().map(|p| p.1).sum::<f64>() / n;
    let var: f64 = recent.iter().map(|p| (p.0 - mx).powi(2)).sum();
    if var == 0.0 {
        return None;
    }
    let slope = recent.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / var;
    if slope <= 0.0 {
        return None;
    }
    let (_, latest) = recent[recent.len() - 1];
    let at = now + ((100.0 - latest).max(0.0) / slope).round() as i64;
    (at < resets_at).then_some(at)
}

pub fn lanes(events: &[Event], live: &HashSet<String>, now: i64) -> HashMap<String, Vec<Segment>> {
    let mut open: HashMap<String, (i64, Activity)> = HashMap::new();
    let mut out: HashMap<String, Vec<Segment>> = HashMap::new();
    let close = |out: &mut HashMap<String, Vec<Segment>>,
                 id: &str,
                 to: i64,
                 open: Option<(i64, Activity)>| {
        let lane = out.entry(id.to_string()).or_default();
        if let Some((from, activity)) = open
            && to > from
        {
            lane.push(Segment { from, to, activity });
        }
    };
    let mut sorted: Vec<&Event> = events.iter().collect();
    sorted.sort_by_key(|e| e.t());
    for e in sorted {
        match e {
            Event::Status { t, id, activity } => {
                let prev = open.insert(id.clone(), (*t, *activity));
                close(&mut out, id, *t, prev);
            }
            Event::Paused { t, id } | Event::Killed { t, id } => {
                let prev = open.remove(id);
                close(&mut out, id, *t, prev);
            }
            _ => {}
        }
    }
    for (id, seg) in open {
        let end = if live.contains(&id) { Some(seg) } else { None };
        close(&mut out, &id, now, end);
    }
    out
}

pub fn summarize(events: &[Event], live: &HashSet<String>, now: i64, tz: &TimeZone) -> Snapshot {
    let (five, week, points) = weekly(events);
    let runs_out = week
        .as_ref()
        .and_then(|w| runs_out(&points, now, w.resets_at));
    Snapshot {
        since: events.iter().map(Event::t).min(),
        spend: spend_by_day(events, now, tz),
        weekly: points,
        week,
        five,
        runs_out,
        lanes: lanes(events, live, now),
        month: month(events, now, tz, events.iter().map(Event::t).min()),
    }
}

pub fn with_current(
    segments: &[Segment],
    current: Option<(Activity, i64)>,
    now: i64,
) -> Vec<Segment> {
    let mut out = segments.to_vec();
    let end = out.last().map(|s| s.to);
    if let Some((activity, at)) = current
        && end.is_none_or(|e| e < now)
    {
        let from = end.map_or(at, |e| e.max(at).min(e));
        if from < now {
            out.push(Segment {
                from,
                to: now,
                activity,
            });
        }
    }
    out
}

pub fn shares(lanes: &[Vec<Segment>], from: i64, to: i64) -> [f64; 3] {
    let mut out = [0.0; 3];
    for seg in lanes.iter().flatten() {
        let overlap = seg.to.min(to) - seg.from.max(from);
        if overlap <= 0 {
            continue;
        }
        let slot = match seg.activity {
            Activity::Running => 0,
            Activity::Waiting => 1,
            Activity::Idle => 2,
        };
        out[slot] += overlap as f64;
    }
    out
}

pub fn activity_at(segments: &[Segment], t: i64) -> Option<Activity> {
    segments
        .iter()
        .find(|s| s.from <= t && t < s.to)
        .map(|s| s.activity)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn cost(t: i64, id: &str, usd: f64) -> Event {
        Event::Cost {
            t,
            id: id.into(),
            usd,
        }
    }

    fn limits(t: i64, five: u8, week: u8, resets_at: i64) -> Event {
        Event::Limits {
            t,
            five_hour: Some(Limit {
                used_pct: five,
                resets_at: 1,
            }),
            seven_day: Some(Limit {
                used_pct: week,
                resets_at,
            }),
        }
    }

    fn status(t: i64, id: &str, activity: Activity) -> Event {
        Event::Status {
            t,
            id: id.into(),
            activity,
        }
    }

    #[test]
    fn spend_adds_each_sessions_increases_per_local_day() {
        let tz = TimeZone::UTC;
        let now = 100 * DAY + 3600;
        let events = [
            cost(98 * DAY + 10, "a", 1.0),
            cost(99 * DAY + 10, "a", 3.0),
            cost(99 * DAY + 20, "b", 0.5),
            cost(100 * DAY + 10, "a", 4.5),
            cost(80 * DAY, "c", 9.0),
        ];
        let days = spend_by_day(&events, now, &tz);
        assert_eq!(days.len(), SPEND_DAYS);
        let usd: Vec<f64> = days.iter().map(|d| d.1).collect();
        assert_eq!(&usd[SPEND_DAYS - 3..], [0.0, 2.0, 1.5]);
        assert!(usd[..SPEND_DAYS - 3].iter().all(|u| *u == 0.0));
        assert_eq!(days[SPEND_DAYS - 1].0, Date::new(1970, 4, 11).unwrap());
    }

    #[test]
    fn month_adds_up_this_month_and_compares_with_last_month() {
        let tz = TimeZone::UTC;
        let at = |m: i8, d: i8| {
            Date::new(1970, m, d)
                .unwrap()
                .to_zoned(tz.clone())
                .unwrap()
                .timestamp()
                .as_second()
                + 3600
        };
        let events = [
            cost(at(1, 31), "a", 1.0),
            cost(at(2, 2), "a", 3.0),
            cost(at(2, 20), "a", 10.0),
            cost(at(3, 1), "a", 14.0),
            cost(at(3, 3), "a", 20.0),
            cost(at(3, 4), "b", 2.0),
            cost(at(3, 4) + 60, "b", 3.0),
        ];
        let m = month(&events, at(3, 4), &tz, Some(at(1, 31)));
        assert_eq!(m.days_in_month, 31);
        assert_eq!(m.today, 4);
        assert_eq!(m.spent, 11.0);
        assert_eq!(m.cumulative, [(1, 4.0), (2, 4.0), (3, 10.0), (4, 11.0)]);
        assert_eq!(m.projected, 11.0 / 4.0 * 31.0);
        assert_eq!(m.last_month_by_today, Some(2.0));
        assert_eq!(m.last_month, Some(9.0));
        let fresh = month(&events, at(3, 4), &tz, Some(at(2, 10)));
        assert_eq!((fresh.last_month_by_today, fresh.last_month), (None, None));
    }

    #[test]
    fn weekly_ignores_stale_reports_from_idle_sessions() {
        let events = [
            limits(10, 5, 22, 700),
            limits(20, 1, 1, 700),
            limits(30, 6, 23, 700),
            limits(40, 9, 50, 600),
        ];
        let (five, week, points) = weekly(&events);
        assert_eq!(five.unwrap().used_pct, 9);
        assert_eq!(week.unwrap().used_pct, 23);
        assert_eq!(points, [(10, 22.0), (30, 23.0)]);
    }

    #[test]
    fn weekly_keeps_the_current_window_and_the_latest_limits() {
        let events = [
            limits(10, 5, 90, 50),
            limits(60, 10, 2, 700),
            limits(70, 20, 4, 700),
            cost(80, "a", 1.0),
        ];
        let (five, week, points) = weekly(&events);
        assert_eq!(five.unwrap().used_pct, 20);
        assert_eq!(week.unwrap().used_pct, 4);
        assert_eq!(points, [(60, 2.0), (70, 4.0)]);
        assert_eq!(weekly(&[]), (None, None, vec![]));
    }

    #[test]
    fn the_projection_fits_the_last_six_hours() {
        let h = 3600;
        let points = [(0, 0.0), (10 * h, 40.0), (11 * h, 50.0), (12 * h, 60.0)];
        assert_eq!(runs_out(&points, 12 * h, 100 * h), Some(16 * h));
        assert_eq!(runs_out(&points, 12 * h, 15 * h), None);
        assert_eq!(runs_out(&points[..1], 12 * h, 100 * h), None);
        let flat = [(10 * h, 30.0), (12 * h, 30.0)];
        assert_eq!(runs_out(&flat, 12 * h, 100 * h), None);
    }

    #[test]
    fn the_current_status_fills_in_what_the_log_has_not_seen() {
        let seg = |from, to, activity| Segment { from, to, activity };
        assert_eq!(
            with_current(&[], Some((Activity::Idle, 500)), 900),
            [seg(500, 900, Activity::Idle)]
        );
        let logged = [seg(100, 600, Activity::Running)];
        assert_eq!(
            with_current(&logged, Some((Activity::Idle, 300)), 900),
            [
                seg(100, 600, Activity::Running),
                seg(600, 900, Activity::Idle)
            ]
        );
        let covered = [seg(100, 900, Activity::Running)];
        assert_eq!(
            with_current(&covered, Some((Activity::Idle, 300)), 900),
            covered
        );
        assert_eq!(with_current(&logged, None, 900), logged);
    }

    #[test]
    fn shares_split_the_window_between_states() {
        let seg = |from, to, activity| Segment { from, to, activity };
        let lanes = [
            vec![
                seg(0, 100, Activity::Running),
                seg(100, 200, Activity::Idle),
            ],
            vec![
                seg(150, 250, Activity::Waiting),
                seg(250, 400, Activity::Running),
            ],
        ];
        let [running, waiting, idle] = shares(&lanes, 100, 300);
        assert_eq!((running, waiting, idle), (50.0, 100.0, 100.0));
        assert_eq!(shares(&[], 0, 10), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn lanes_run_until_the_next_event_and_stop_when_paused() {
        let now = 20_000;
        let live: HashSet<String> = ["a".to_string()].into();
        let events = [
            status(1_000, "a", Activity::Running),
            status(2_000, "a", Activity::Waiting),
            status(3_000, "a", Activity::Idle),
            status(1_500, "b", Activity::Running),
            Event::Paused {
                t: 2_500,
                id: "b".into(),
            },
            status(1_000, "c", Activity::Idle),
        ];
        let l = lanes(&events, &live, now);
        let seg = |from, to, activity| Segment { from, to, activity };
        assert_eq!(
            l["a"],
            [
                seg(1_000, 2_000, Activity::Running),
                seg(2_000, 3_000, Activity::Waiting),
                seg(3_000, now, Activity::Idle),
            ]
        );
        assert_eq!(l["b"], [seg(1_500, 2_500, Activity::Running)]);
        assert_eq!(l["c"], []);
        assert_eq!(activity_at(&l["a"], 2_500), Some(Activity::Waiting));
        assert_eq!(activity_at(&l["b"], 2_600), None);
    }
}
