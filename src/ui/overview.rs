use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Points};
use ratatui::widgets::{Axis, Bar, BarChart, BarGroup, Chart, Dataset, GraphType, Paragraph};

use super::{WAITING, dim, glyph_style, limit_style, pad, panel, title, titled};
use crate::app::App;
use crate::format::{ago, clock, day_clock, now, truncate};
use crate::overview::{LANE_SECS, Segment, Snapshot, activity_at, shares, with_current};
use crate::rows::{self, Glyph};
use crate::state::Session;
use crate::status::Activity;

const NAME_W: usize = 14;
const WEEK: i64 = 7 * 86_400;
const WIDE: u16 = 100;
const TOP_ROWS: u16 = 10;
const CHART_ROWS: u16 = 18;
const PIE_ROWS: usize = 6;

pub fn draw(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, body: Rect) {
    if body.height < 2 || body.width < 4 {
        return;
    }
    let [strip, rest] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(body);
    f.render_widget(Paragraph::new(strip_line(app)), strip);
    let live: Vec<&Session> = app.state.sessions.iter().filter(|s| !s.paused).collect();
    let n = live.len().max(1) as u16;
    if body.width >= WIDE {
        let rows = live.len().max(projects(app, labels).len()).max(PIE_ROWS) as u16;
        let top_h = rest
            .height
            .saturating_sub(rows + 3)
            .clamp(TOP_ROWS.min(rest.height), CHART_ROWS);
        let [top, bottom, _] = Layout::vertical([
            Constraint::Length(top_h),
            Constraint::Length(rows + 3),
            Constraint::Min(0),
        ])
        .areas(rest);
        let [limits, spend, month] = Layout::horizontal([
            Constraint::Percentage(34),
            Constraint::Percentage(33),
            Constraint::Min(0),
        ])
        .areas(top);
        let [activity, pie, costs, context] = Layout::horizontal([
            Constraint::Percentage(36),
            Constraint::Percentage(18),
            Constraint::Percentage(23),
            Constraint::Min(0),
        ])
        .areas(bottom);
        draw_limits(f, app, limits);
        draw_spend(f, app, spend);
        draw_month(f, app, month);
        draw_activity(f, app, &live, activity);
        draw_pie(f, app, &live, pie);
        draw_costs(f, app, labels, costs);
        draw_context(f, app, context);
    } else {
        let [limits, spend, month, activity, pie, costs, context] = Layout::vertical([
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(12),
            Constraint::Length(n + 3),
            Constraint::Length(9),
            Constraint::Length(projects(app, labels).len().max(1) as u16 + 2),
            Constraint::Min(3),
        ])
        .areas(rest);
        draw_limits(f, app, limits);
        draw_spend(f, app, spend);
        draw_month(f, app, month);
        draw_activity(f, app, &live, activity);
        draw_pie(f, app, &live, pie);
        draw_costs(f, app, labels, costs);
        draw_context(f, app, context);
    }
}

fn money(usd: f64) -> String {
    if usd < 1000.0 {
        return crate::cost::format(usd);
    }
    let digits = format!("{:.0}", usd);
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("${out}")
}

fn ordinal(d: i8) -> String {
    let suffix = match (d % 10, d % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{d}{suffix}")
}

fn draw_month(f: &mut Frame, app: &App, area: Rect) {
    let block = panel(titled("this month in koketang", None));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if let Some(n) = waiting_note(app) {
        return note(f, inner, n);
    }
    let Some(snap) = &app.overview else { return };
    let m = &snap.month;
    if m.days_in_month == 0 {
        return note(f, inner, &collecting(snap));
    }
    let over = app.budget.is_some_and(|b| m.projected > b);
    let mut lines = Vec::new();
    match app.budget {
        Some(b) => {
            let pct = (m.spent / b * 100.0).round().clamp(0.0, 999.0) as u8;
            lines.push(Line::from(vec![
                Span::styled(format!(" {} spent", money(m.spent)), super::bold()),
                Span::raw(format!(
                    " · {} left of {}",
                    money((b - m.spent).max(0.0)),
                    money(b)
                )),
            ]));
            let bar_w = (inner.width as usize).saturating_sub(9).clamp(4, 30);
            lines.push(Line::from(vec![
                Span::raw(" "),
                Span::styled(
                    format!("[{}] {pct}%", eighths(m.spent / b, bar_w)),
                    limit_style(pct.min(100)),
                ),
            ]));
        }
        None => {
            lines.push(Line::styled(
                format!(" {} spent this month", money(m.spent)),
                super::bold(),
            ));
            lines.push(Line::styled(" set monthly_budget in config.toml", dim()));
        }
    }
    let mut pace = vec![Span::raw(format!(
        " on pace for {} by the {}",
        money(m.projected),
        ordinal(m.days_in_month)
    ))];
    if over {
        pace.push(Span::styled(", over budget", Style::new().fg(Color::Red)));
    }
    lines.push(Line::from(pace));
    if let Some(before) = m.last_month_by_today {
        let trend = if before > 0.0 {
            let change = (m.spent - before) / before * 100.0;
            let word = if change >= 0.0 { "up" } else { "down" };
            format!(", {word} {:.0}%", change.abs())
        } else {
            String::new()
        };
        lines.push(Line::styled(
            format!(
                " last month by the {} {}{trend}",
                ordinal(m.today),
                money(before)
            ),
            dim(),
        ));
    }
    let used = lines.len() as u16;
    f.render_widget(Paragraph::new(lines), inner);
    let chart = Rect::new(
        inner.x,
        inner.y + used,
        inner.width,
        inner.height.saturating_sub(used),
    );
    if chart.height < 4 {
        return;
    }
    let days = f64::from(m.days_in_month);
    let top = app
        .budget
        .unwrap_or(0.0)
        .max(m.projected)
        .max(m.spent)
        .max(1.0);
    let points: Vec<(f64, f64)> = m
        .cumulative
        .iter()
        .map(|(d, usd)| (f64::from(*d), *usd))
        .collect();
    let pace: Vec<(f64, f64)> = (0..=30)
        .map(|i| {
            let d = f64::from(m.today) + (days - f64::from(m.today)) * f64::from(i) / 30.0;
            (d, m.projected / days * d)
        })
        .collect();
    let budget: Vec<(f64, f64)> = app
        .budget
        .map(|b| {
            (0..=40)
                .map(|i| (1.0 + (days - 1.0) * f64::from(i) / 40.0, b))
                .collect()
        })
        .unwrap_or_default();
    let line = if over {
        Style::new().fg(Color::Red)
    } else {
        Style::new().fg(Color::Cyan)
    };
    let sets = vec![
        Dataset::default()
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(line)
            .data(&points),
        Dataset::default()
            .marker(Marker::Braille)
            .graph_type(GraphType::Scatter)
            .style(line)
            .data(&pace),
        Dataset::default()
            .marker(Marker::Braille)
            .graph_type(GraphType::Scatter)
            .style(Style::new().fg(WAITING))
            .data(&budget),
    ];
    f.render_widget(
        Chart::new(sets)
            .x_axis(
                Axis::default()
                    .bounds([1.0, days])
                    .labels(["1".to_string(), ordinal(m.days_in_month)])
                    .style(dim()),
            )
            .y_axis(
                Axis::default()
                    .bounds([0.0, top * 1.05])
                    .labels(["$0".to_string(), money(top)])
                    .style(dim()),
            ),
        chart,
    );
}

fn strip_line(app: &App) -> Line<'static> {
    let mut counts = [0usize; 4];
    for s in &app.state.sessions {
        counts[rows::glyph(s, app.statuses.get(&s.id)) as usize] += 1;
    }
    let mut spans = vec![Span::raw(" ")];
    for (g, word) in [
        (Glyph::Waiting, "waiting"),
        (Glyph::Running, "running"),
        (Glyph::Idle, "idle"),
        (Glyph::Paused, "paused"),
    ] {
        let c = counts[g as usize];
        if c == 0 {
            continue;
        }
        if spans.len() > 1 {
            spans.push(Span::raw("   "));
        }
        spans.push(Span::styled(
            format!("{} {c} {word}", g.char()),
            glyph_style(g),
        ));
        if g == Glyph::Waiting
            && let Some((id, at)) = app.longest_waiting()
            && let Some(s) = app.state.session(id)
        {
            spans.push(Span::raw("  longest "));
            spans.push(Span::styled(s.name.clone(), title()));
            spans.push(Span::styled(
                format!(" {}", ago(now() - at)),
                Style::new().fg(WAITING),
            ));
        }
    }
    if spans.len() == 1 {
        spans.push(Span::styled("no sessions yet", dim()));
    }
    Line::from(spans)
}

fn waiting_note(app: &App) -> Option<&'static str> {
    if !app.metrics_on {
        Some("metrics are off in config.toml")
    } else if app.overview.is_none() {
        Some("loading…")
    } else {
        None
    }
}

fn collecting(snap: &Snapshot) -> String {
    match snap.since {
        Some(t) => format!("collecting since {}", day_clock(t)),
        None => "no data yet, it fills in as sessions run".into(),
    }
}

fn note(f: &mut Frame, area: Rect, text: &str) {
    f.render_widget(
        Paragraph::new(Line::styled(format!(" {text}"), dim())),
        area,
    );
}

fn draw_limits(f: &mut Frame, app: &App, area: Rect) {
    let block = panel(titled("weekly limit", None));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if let Some(n) = waiting_note(app) {
        return note(f, inner, n);
    }
    let Some(snap) = &app.overview else { return };
    let Some(week) = &snap.week else {
        return note(f, inner, &collecting(snap));
    };
    let t = now();
    let mut head = vec![
        Span::raw(" "),
        Span::styled(
            format!("weekly {}%", week.used_pct),
            limit_style(week.used_pct),
        ),
        Span::raw("  "),
    ];
    match snap.runs_out {
        Some(at) => head.push(Span::styled(
            format!("runs out {}", day_clock(at)),
            Style::new().fg(Color::Red),
        )),
        None => head.push(Span::styled("on track", Style::new().fg(Color::Green))),
    }
    if let Some(five) = &snap.five {
        head.push(Span::raw("   "));
        head.push(Span::styled(
            format!("5-hour {}%", five.used_pct),
            limit_style(five.used_pct),
        ));
        head.push(Span::styled(
            format!(" (resets {})", clock(five.resets_at)),
            dim(),
        ));
    }
    let [top, chart] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    f.render_widget(Paragraph::new(Line::from(head)), top);
    if chart.height < 3 {
        return;
    }
    let start = week.resets_at - WEEK;
    let points: Vec<(f64, f64)> = snap
        .weekly
        .iter()
        .map(|(x, y)| ((x - start) as f64, *y))
        .collect();
    let latest = points.last().map_or(0.0, |p| p.1);
    let end = snap.runs_out.unwrap_or(week.resets_at);
    let rate = if end > t {
        (if snap.runs_out.is_some() {
            100.0
        } else {
            latest
        } - latest)
            / (end - t) as f64
    } else {
        0.0
    };
    let projection: Vec<(f64, f64)> = (0..40)
        .map(|i| {
            let x = t + (end - t) * i / 40;
            ((x - start) as f64, latest + rate * (x - t) as f64)
        })
        .collect();
    let colour = limit_style(week.used_pct);
    let mut datasets = vec![
        Dataset::default()
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(colour)
            .data(&points),
        Dataset::default()
            .marker(Marker::Braille)
            .graph_type(GraphType::Scatter)
            .style(colour)
            .data(&points),
    ];
    if snap.runs_out.is_some() {
        datasets.push(
            Dataset::default()
                .marker(Marker::Braille)
                .graph_type(GraphType::Scatter)
                .style(colour)
                .data(&projection),
        );
    }
    let day = |x: i64| {
        jiff::Timestamp::from_second(x)
            .map(|ts| {
                ts.to_zoned(jiff::tz::TimeZone::system())
                    .strftime("%a")
                    .to_string()
            })
            .unwrap_or_default()
    };
    let chart_w = Chart::new(datasets)
        .x_axis(
            Axis::default()
                .bounds([0.0, WEEK as f64])
                .labels([day(start), day(start + WEEK / 2), day(week.resets_at)])
                .style(dim()),
        )
        .y_axis(
            Axis::default()
                .bounds([0.0, 100.0])
                .labels(["0%", "50%", "100%"])
                .style(dim()),
        );
    f.render_widget(chart_w, chart);
}

fn draw_spend(f: &mut Frame, app: &App, area: Rect) {
    let block = panel(titled("spend in koketang, last 14 days", None));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if let Some(n) = waiting_note(app) {
        return note(f, inner, n);
    }
    let Some(snap) = &app.overview else { return };
    if snap.spend.iter().all(|d| d.1 == 0.0) {
        return note(f, inner, &collecting(snap));
    }
    let total: f64 = snap.spend.iter().map(|d| d.1).sum();
    let head = Line::from(vec![
        Span::raw(" "),
        Span::styled(
            format!(
                "{} total · {}/day",
                crate::cost::format(total),
                crate::cost::format(total / snap.spend.len() as f64)
            ),
            super::bold(),
        ),
    ]);
    let [top, chart] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    f.render_widget(Paragraph::new(head), top);
    let n = snap.spend.len() as u16;
    let width = (chart.width.saturating_sub(1) / n.max(1))
        .saturating_sub(1)
        .max(1);
    let last = snap.spend.len().saturating_sub(1);
    let bars: Vec<Bar> = snap
        .spend
        .iter()
        .enumerate()
        .map(|(i, (d, usd))| {
            let style = if i == last {
                Style::new().fg(Color::Cyan)
            } else {
                Style::new()
            };
            Bar::default()
                .value((usd * 100.0).round() as u64)
                .text_value(String::new())
                .label(Line::from(d.day().to_string()))
                .style(style)
        })
        .collect();
    f.render_widget(
        BarChart::default()
            .data(BarGroup::default().bars(&bars))
            .bar_width(width)
            .bar_gap(1),
        Rect::new(
            chart.x + 1,
            chart.y,
            chart.width.saturating_sub(1),
            chart.height,
        ),
    );
}

fn lane_char(a: Option<Activity>) -> (char, Style) {
    match a {
        Some(Activity::Running) => ('▓', Style::new().fg(Color::Green)),
        Some(Activity::Waiting) => ('▒', Style::new().fg(WAITING)),
        Some(Activity::Idle) => ('░', Style::new()),
        None => (' ', Style::new()),
    }
}

fn draw_activity(f: &mut Frame, app: &App, live: &[&Session], area: Rect) {
    let mut t = titled("activity, last 3h", None);
    for a in [Activity::Running, Activity::Waiting, Activity::Idle] {
        let (c, style) = lane_char(Some(a));
        t.spans.push(Span::styled(c.to_string(), style));
        t.spans.push(Span::styled(
            match a {
                Activity::Running => " running ",
                Activity::Waiting => " waiting ",
                Activity::Idle => " idle ",
            },
            dim(),
        ));
    }
    let block = panel(t);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if let Some(n) = waiting_note(app) {
        return note(f, inner, n);
    }
    let Some(snap) = &app.overview else { return };
    if live.is_empty() {
        return note(f, inner, "no live sessions");
    }
    let cells = (inner.width as usize).saturating_sub(NAME_W + 2).max(1);
    let t = now();
    let from = t - LANE_SECS;
    let step = LANE_SECS as f64 / cells as f64;
    let mut lines = Vec::new();
    for s in live {
        let segs = lane(app, snap, s, t);
        let segs = segs.as_slice();
        let mut spans = vec![Span::raw(format!(
            " {}",
            pad(&truncate(&s.name, NAME_W - 1), NAME_W)
        ))];
        for i in 0..cells {
            let at = from + ((i as f64 + 0.5) * step) as i64;
            let (c, style) = lane_char(activity_at(segs, at));
            spans.push(Span::styled(c.to_string(), style));
        }
        lines.push(Line::from(spans));
    }
    let axis = {
        let left = clock(from);
        let mid = clock(from + LANE_SECS / 2);
        let right = clock(t);
        let mut row = vec![' '; cells];
        for (pos, text) in [
            (0, &left),
            (cells / 2, &mid),
            (cells.saturating_sub(right.len()), &right),
        ] {
            for (j, ch) in text.chars().enumerate() {
                if let Some(slot) = row.get_mut(pos + j) {
                    *slot = ch;
                }
            }
        }
        format!(
            " {}{}",
            " ".repeat(NAME_W),
            row.into_iter().collect::<String>()
        )
    };
    lines.push(Line::styled(axis, dim()));
    f.render_widget(Paragraph::new(lines), inner);
}

fn lane(app: &App, snap: &Snapshot, s: &Session, t: i64) -> Vec<Segment> {
    let logged = snap
        .lanes
        .get(&s.id.to_string())
        .map_or(&[][..], Vec::as_slice);
    let current = app.statuses.get(&s.id).map(|st| (st.activity, st.at));
    with_current(logged, current, t)
}

fn draw_pie(f: &mut Frame, app: &App, live: &[&Session], area: Rect) {
    let block = panel(titled("time, last 3h", None));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if let Some(n) = waiting_note(app) {
        return note(f, inner, n);
    }
    let Some(snap) = &app.overview else { return };
    let t = now();
    let lanes: Vec<Vec<Segment>> = live.iter().map(|s| lane(app, snap, s, t)).collect();
    let parts = shares(&lanes, t - LANE_SECS, t);
    let total: f64 = parts.iter().sum();
    if total <= 0.0 || inner.height < 2 {
        return note(f, inner, "no activity yet");
    }
    let kinds = [Activity::Running, Activity::Waiting, Activity::Idle];
    let pie_w = (inner.height * 2)
        .min(inner.width.saturating_sub(14))
        .max(2);
    let [pie, legend] =
        Layout::horizontal([Constraint::Length(pie_w), Constraint::Min(0)]).areas(inner);
    let (dots_w, dots_h) = (f64::from(pie.width) * 2.0, f64::from(pie.height) * 4.0);
    let r = (dots_w / 2.0).min(dots_h / 2.0) - 0.5;
    let mut slices: [Vec<(f64, f64)>; 3] = Default::default();
    for gx in 0..dots_w as usize {
        for gy in 0..dots_h as usize {
            let (x, y) = (
                gx as f64 + 0.5 - dots_w / 2.0,
                dots_h / 2.0 - gy as f64 - 0.5,
            );
            if x * x + y * y > r * r {
                continue;
            }
            let turn = (x.atan2(y).rem_euclid(std::f64::consts::TAU)) / std::f64::consts::TAU;
            let mut edge = 0.0;
            let slot = parts
                .iter()
                .position(|p| {
                    edge += p / total;
                    turn < edge
                })
                .unwrap_or(2);
            slices[slot].push((x, y));
        }
    }
    let canvas = Canvas::default()
        .marker(Marker::Braille)
        .x_bounds([-dots_w / 2.0, dots_w / 2.0])
        .y_bounds([-dots_h / 2.0, dots_h / 2.0])
        .paint(|ctx| {
            for (i, coords) in slices.iter().enumerate() {
                let color = lane_char(Some(kinds[i])).1.fg.unwrap_or(Color::Reset);
                ctx.draw(&Points { coords, color });
            }
        });
    f.render_widget(canvas, pie);
    let mut lines = vec![Line::default(); usize::from(legend.height.saturating_sub(3) / 2)];
    for (i, a) in kinds.iter().enumerate() {
        let (_, style) = lane_char(Some(*a));
        let word = match a {
            Activity::Running => "running",
            Activity::Waiting => "waiting",
            Activity::Idle => "idle",
        };
        lines.push(Line::from(vec![
            Span::styled(format!(" ■ {word}"), style),
            Span::raw(format!(" {:.0}%", parts[i] / total * 100.0)),
        ]));
    }
    f.render_widget(Paragraph::new(lines), legend);
}

fn projects(app: &App, labels: &HashMap<PathBuf, String>) -> Vec<(String, f64)> {
    let mut by: HashMap<String, f64> = HashMap::new();
    for s in &app.state.sessions {
        if let Some(c) = app.costs.get(&s.id) {
            *by.entry(rows::group_label(&s.group, labels)).or_default() += c;
        }
    }
    for k in &app.history {
        if let Some(c) = k.cost {
            *by.entry(rows::group_label(&k.group, labels)).or_default() += c;
        }
    }
    let mut list: Vec<(String, f64)> = by.into_iter().filter(|(_, c)| *c > 0.0).collect();
    list.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list
}

fn eighths(frac: f64, width: usize) -> String {
    let units = (frac.clamp(0.0, 1.0) * (width * 8) as f64).round() as usize;
    let full = units / 8;
    let part = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'][units % 8];
    let mut s = "█".repeat(full);
    if full < width && !units.is_multiple_of(8) {
        s.push(part);
    }
    pad(&s, width)
}

fn draw_costs(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, area: Rect) {
    let block = panel(titled("cost by project", None));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let list = projects(app, labels);
    if list.is_empty() {
        return note(f, inner, "no cost yet");
    }
    let max = list[0].1;
    let money: Vec<String> = list.iter().map(|(_, c)| crate::cost::format(*c)).collect();
    let money_w = money.iter().map(String::len).max().unwrap_or(0);
    let name_w = list
        .iter()
        .map(|(n, _)| n.chars().count())
        .max()
        .unwrap_or(0)
        .min(NAME_W);
    let bar_w = (inner.width as usize)
        .saturating_sub(name_w + money_w + 5)
        .max(1);
    let lines: Vec<Line> = list
        .iter()
        .zip(&money)
        .map(|((name, c), m)| {
            Line::from(vec![
                Span::styled(
                    format!(" {}  ", pad(&truncate(name, name_w), name_w)),
                    super::repo(),
                ),
                Span::raw(eighths(c / max, bar_w)),
                Span::styled(format!(" {m:>money_w$}"), dim()),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_context(f: &mut Frame, app: &App, area: Rect) {
    let block = panel(titled("context", None));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let mut list: Vec<(&Session, u8)> = app
        .state
        .sessions
        .iter()
        .filter(|s| !s.paused)
        .filter_map(|s| {
            app.usage
                .get(&s.id)
                .and_then(|u| u.context_pct)
                .map(|p| (s, p))
        })
        .collect();
    if list.is_empty() {
        return note(f, inner, "no context data yet");
    }
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
    let name_w = (inner.width as usize).saturating_sub(20).clamp(4, NAME_W);
    let lines: Vec<Line> = list
        .iter()
        .map(|(s, p)| {
            Line::from(vec![
                Span::raw(format!(" {} ", pad(&truncate(&s.name, name_w), name_w))),
                Span::styled(
                    format!("[{}]", eighths(f64::from(*p) / 100.0, 10)),
                    limit_style(*p),
                ),
                Span::styled(format!(" {p:>3}%"), limit_style(*p)),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}
