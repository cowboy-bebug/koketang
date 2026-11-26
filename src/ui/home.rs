use std::collections::HashMap;
use std::path::PathBuf;

use ansi_to_tui::IntoText;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::Paragraph;

use super::{
	LIST_WIDTH, WAITING, diff_spans, dim, heading, highlight, key, name, pad, pad_left,
	session_glyph,
};
use crate::app::{App, Selection};
use crate::format::{ago, now};
use crate::lifecycle::worktree_missing;
use crate::rows::{self, Row};
use crate::state::Group;

const AGO_WIDTH: usize = 4;

pub fn draw(
	f: &mut Frame,
	app: &App,
	labels: &HashMap<PathBuf, String>,
	body: Rect,
	preview: Option<Rect>,
) {
	if body.height == 0 {
		return;
	}
	let empty = app.state.sessions.is_empty() && app.state.projects.is_empty();
	let preview = preview.filter(|_| !empty);
	let list_w = if preview.is_some() {
		LIST_WIDTH - 1
	} else {
		body.width
	};
	let list = Rect::new(body.x, body.y, list_w.min(body.width), body.height);
	draw_list(f, app, list);
	if let Some(content) = preview {
		let sep_x = body.x + LIST_WIDTH;
		let sep: Vec<Line> = (0..body.height).map(|_| Line::styled("│", dim())).collect();
		f.render_widget(
			Paragraph::new(sep),
			Rect::new(sep_x, body.y, 1, body.height),
		);
		draw_preview(f, app, labels, body, content);
	}
}

fn draw_list(f: &mut Frame, app: &App, area: Rect) {
	let rows = app.visible_rows();
	let height = area.height as usize;
	let selected = app.selected_index();
	let offset = selected.map_or(0, |i| (i + 1).saturating_sub(height));
	let width = area.width as usize;
	let lines: Vec<Line> = rows
		.iter()
		.enumerate()
		.skip(offset)
		.take(height)
		.map(|(i, row)| {
			let line = row_line(app, row, width);
			if Some(i) == selected {
				let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
				Line::styled(pad(&text, width), highlight())
			} else {
				line
			}
		})
		.collect();
	f.render_widget(Paragraph::new(lines), area);
}

fn row_line(app: &App, row: &Row, width: usize) -> Line<'static> {
	match row {
		Row::Placeholder => Line::styled("  n start a session  ·  A add a project", dim()),
		Row::Heading {
			label, collapsed, ..
		} => {
			let text = if *collapsed {
				format!("  ▸ {label}")
			} else {
				format!("  {label}")
			};
			Line::styled(pad(&text, width), heading())
		}
		Row::Session(id) => {
			let Some(s) = app.state.session(*id) else {
				return Line::default();
			};
			let (glyph, gstyle) = session_glyph(app, s);
			let name_w = width.saturating_sub(7 + AGO_WIDTH + 1);
			let (age, age_style) = if worktree_missing(s) {
				("gone".to_string(), Style::new().fg(WAITING))
			} else {
				(ago(now() - rows::active_at(s, &app.statuses)), dim())
			};
			Line::from(vec![
				Span::raw("    "),
				Span::styled(glyph, gstyle),
				Span::raw("  "),
				Span::styled(pad(&s.name, name_w), name()),
				Span::raw(" "),
				Span::styled(pad_left(&age, AGO_WIDTH), age_style),
			])
		}
	}
}

fn draw_heading_preview(
	f: &mut Frame,
	app: &App,
	labels: &HashMap<PathBuf, String>,
	group: &Group,
	body: Rect,
	content: Rect,
) {
	let header = Rect::new(content.x, body.y, content.width, 1);
	let label = rows::group_label(group, labels);
	f.render_widget(Paragraph::new(Span::styled(label, heading())), header);
	let n = app.state.sessions_in(group).count();
	let count = if n == 1 {
		"1 session".to_string()
	} else {
		format!("{n} sessions")
	};
	let toggle = if app.collapsed.contains(group) {
		"expand"
	} else {
		"collapse"
	};
	let mut hints = vec![("enter", toggle), ("n", "new session")];
	if matches!(group, Group::Project(_)) {
		hints.push(("J/K", "move"));
	}
	let mut keys = Vec::new();
	for (i, (k, d)) in hints.into_iter().enumerate() {
		if i > 0 {
			keys.push(Span::styled("  ·  ", dim()));
		}
		keys.push(Span::styled(k, key()));
		keys.push(Span::raw(format!(" {d}")));
	}
	let lines = vec![
		Line::styled(count, dim()),
		Line::default(),
		Line::from(keys),
	];
	f.render_widget(Paragraph::new(lines), content);
}

fn draw_preview(
	f: &mut Frame,
	app: &App,
	labels: &HashMap<PathBuf, String>,
	body: Rect,
	content: Rect,
) {
	if let Some(Selection::Heading(g)) = &app.selection {
		draw_heading_preview(f, app, labels, g, body, content);
		return;
	}
	let Some(s) = app.selected_session() else {
		return;
	};
	let mut header = vec![Span::styled(s.name.clone(), heading())];
	if let Some(b) = &s.branch {
		header.push(Span::raw("  "));
		header.push(Span::styled(b.clone(), dim()));
	}
	let diff = diff_spans(app.stats.get(&s.id));
	if !diff.is_empty() {
		header.push(Span::raw("  "));
		header.extend(diff);
	}
	if let Some(pr) = app.prs.get(&s.id) {
		header.push(Span::raw("  "));
		header.push(Span::styled(pr.clone(), Style::new().fg(Color::Cyan)));
	}
	let header_area = Rect::new(content.x, body.y, content.width, 1);
	f.render_widget(Paragraph::new(Line::from(header)), header_area);

	let text = if s.paused {
		Text::styled("paused", dim())
	} else if app.creating.contains(&s.id) {
		Text::styled("starting…", dim())
	} else {
		let raw = app.previews.get(&s.id).map(String::as_str).unwrap_or("");
		let mut t = raw
			.into_text()
			.unwrap_or_else(|_| Text::raw(raw.to_string()));
		while t.lines.last().is_some_and(|l| l.width() == 0) {
			t.lines.pop();
		}
		let skip = t.lines.len().saturating_sub(content.height as usize);
		Text::from(t.lines.into_iter().skip(skip).collect::<Vec<_>>())
	};
	f.render_widget(Paragraph::new(text), content);
}
