use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{WAITING, bold, dim, glyph_style, pad, session_glyph};
use crate::app::App;
use crate::format::{ago, now};
use crate::lifecycle::worktree_missing;
use crate::rows::{self, Glyph, Row};
use crate::state::Session;
use crate::status::last_line;

const COLUMNS: [(&str, usize); 7] = [
	("NAME", 20),
	("REPO", 14),
	("BRANCH", 20),
	("DIFF", 11),
	("PR", 7),
	("AGE", 5),
	("ACTIVE", 8),
];
const PREFIX: usize = 4;

pub fn draw(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, body: Rect) {
	if body.height == 0 {
		return;
	}
	let width = body.width as usize;
	let mut lines = vec![
		totals(app),
		Line::styled("─".repeat(width), dim()),
		header(),
	];
	let fixed: usize = PREFIX + COLUMNS.iter().map(|(_, w)| w).sum::<usize>();
	let last_w = width.saturating_sub(fixed);
	let room = (body.height as usize).saturating_sub(lines.len());
	let rows = app.visible_rows();
	let selected = app.selected_index();
	let offset = selected.map_or(0, |i| (i + 1).saturating_sub(room));
	for (i, row) in rows.iter().enumerate().skip(offset).take(room) {
		let Row::Session(id) = row else { continue };
		let Some(s) = app.state.session(*id) else {
			continue;
		};
		let line = session_line(app, labels, s, last_w);
		if Some(i) == selected {
			let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
			lines.push(Line::styled(
				pad(&text, width),
				Style::new().add_modifier(Modifier::REVERSED),
			));
		} else {
			lines.push(line);
		}
	}
	f.render_widget(Paragraph::new(lines), body);
}

fn totals(app: &App) -> Line<'static> {
	let mut counts = [0usize; 4];
	for s in &app.state.sessions {
		let g = rows::glyph(s, app.statuses.get(&s.id));
		counts[g as usize] += 1;
	}
	let mut spans = vec![Span::raw(" ")];
	for (g, word) in [
		(Glyph::Running, "running"),
		(Glyph::Waiting, "waiting"),
		(Glyph::Idle, "idle"),
		(Glyph::Paused, "paused"),
	] {
		spans.push(Span::styled(
			format!("{} {} {word}", g.char(), counts[g as usize]),
			glyph_style(g),
		));
		spans.push(Span::raw("    "));
	}
	let (add, del) = app
		.stats
		.values()
		.fold((0, 0), |(a, d), (x, y)| (a + x, d + y));
	spans.push(Span::raw(" "));
	spans.push(Span::styled(
		format!("+{add}"),
		Style::new().fg(Color::Green),
	));
	spans.push(Span::raw(" "));
	spans.push(Span::styled(format!("−{del}"), Style::new().fg(Color::Red)));
	spans.push(Span::styled(
		format!("   {} PRs", app.prs.len()),
		Style::new().fg(Color::Cyan),
	));
	Line::from(spans)
}

fn header() -> Line<'static> {
	let mut text = " ".repeat(PREFIX);
	for (name, w) in COLUMNS {
		text.push_str(&pad(name, w));
	}
	text.push_str("LAST");
	Line::styled(text, bold().fg(Color::DarkGray))
}

fn session_line(
	app: &App,
	labels: &HashMap<PathBuf, String>,
	s: &Session,
	last_w: usize,
) -> Line<'static> {
	let (glyph, gstyle) = session_glyph(app, s);
	let t = now();
	let cell = |text: &str, i: usize| {
		let w = COLUMNS[i].1;
		pad(text, w.saturating_sub(2)) + "  "
	};
	let diff = app
		.stats
		.get(&s.id)
		.map(|(a, d)| format!("+{a} −{d}"))
		.unwrap_or_default();
	let (active, active_style) = if worktree_missing(s) {
		("gone".to_string(), Style::new().fg(WAITING))
	} else {
		(ago(t - rows::active_at(s, &app.statuses)), dim())
	};
	let status = app.statuses.get(&s.id);
	let waiting = rows::glyph(s, status) == Glyph::Waiting;
	let last = if app.creating.contains(&s.id) {
		"starting".to_string()
	} else {
		last_line(s.paused, status)
	};
	Line::from(vec![
		Span::raw(" "),
		Span::styled(glyph, gstyle),
		Span::raw("  "),
		Span::raw(cell(&s.name, 0)),
		Span::styled(cell(&rows::group_label(&s.group, labels), 1), dim()),
		Span::styled(cell(s.branch.as_deref().unwrap_or(""), 2), dim()),
		Span::raw(cell(&diff, 3)),
		Span::styled(
			cell(app.prs.get(&s.id).map_or("", String::as_str), 4),
			Style::new().fg(Color::Cyan),
		),
		Span::styled(cell(&ago(t - s.created_at), 5), dim()),
		Span::styled(cell(&active, 6), active_style),
		Span::styled(
			pad(&last, last_w).trim_end().to_string(),
			if waiting {
				Style::new().fg(WAITING)
			} else {
				Style::new()
			},
		),
	])
}
