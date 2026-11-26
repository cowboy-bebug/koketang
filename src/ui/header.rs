use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{dim, glyph_style, logo, panel};
use crate::app::App;
use crate::cost;
use crate::rows::{self, Glyph};

pub const HEIGHT: u16 = 6;

const LOGO: [&str; 4] = [
	r" _                   _                 _          ",
	r"| |__  __ _   _ _   (_)  _ _    __ _  | |__   ___ ",
	r"| / / / _` | | ' \  | | | ' \  / _` | | '_ \ / -_)",
	r"|_\_\ \__,_| |_||_| |_| |_||_| \__,_| |_.__/ \___|",
];

const ICON_W: u16 = 13;

fn icon() -> Vec<Line<'static>> {
	let crab = Style::new().fg(Color::Red);
	vec![
		Line::from(vec![Span::styled(r"   (\/)(\/)  ", crab)]),
		Line::from(vec![
			Span::raw("  ___"),
			Span::styled(r"\o.o/", crab),
			Span::raw("___"),
		]),
		Line::raw(r"  \_________/"),
		Line::raw(r"   \_______/ "),
	]
}

fn plural(n: usize, word: &str) -> String {
	if n == 1 {
		format!("1 {word}")
	} else {
		format!("{n} {word}s")
	}
}

fn info(app: &App) -> Vec<Line<'static>> {
	let n = app.state.sessions.len();
	let summary = if n == 0 {
		"no sessions".to_string()
	} else {
		format!(
			"{} in {}",
			plural(n, "session"),
			plural(app.state.projects.len(), "project")
		)
	};
	let mut counts = [0usize; 4];
	for s in &app.state.sessions {
		counts[rows::glyph(s, app.statuses.get(&s.id)) as usize] += 1;
	}
	let mut status = Vec::new();
	for (g, word) in [
		(Glyph::Running, "running"),
		(Glyph::Waiting, "waiting"),
		(Glyph::Idle, "idle"),
		(Glyph::Paused, "paused"),
	] {
		let c = counts[g as usize];
		if c == 0 {
			continue;
		}
		if !status.is_empty() {
			status.push(Span::raw("   "));
		}
		status.push(Span::styled(
			format!("{} {c} {word}", g.char()),
			glyph_style(g),
		));
	}
	let cost = if app.costs.is_empty() {
		Line::default()
	} else {
		Line::from(vec![
			Span::styled("cost ", dim()),
			Span::raw(cost::format(app.costs.values().sum())),
		])
	};
	let filter = match &app.filter {
		Some(f) if !app.filter_editing => Line::from(vec![
			Span::styled("filter ", dim()),
			Span::raw(format!("/{}", f.text)),
		]),
		_ => Line::default(),
	};
	vec![Line::raw(summary), Line::from(status), cost, filter]
}

pub fn draw(f: &mut Frame, app: &App, area: Rect) {
	let title = Line::from(Span::styled(
		format!(" kaninabe {} ", env!("CARGO_PKG_VERSION")),
		logo(),
	));
	let block = panel(title);
	let inner = block.inner(area);
	f.render_widget(block, area);
	let left = Rect::new(
		inner.x + 1,
		inner.y,
		inner.width.saturating_sub(1),
		inner.height,
	);
	f.render_widget(Paragraph::new(info(app)), left);
	let logo_w = LOGO[0].len() as u16;
	if inner.width >= logo_w + 50 {
		let right = Rect::new(inner.right() - logo_w - 1, inner.y, logo_w, inner.height);
		let lines: Vec<Line> = LOGO.iter().map(|l| Line::styled(*l, logo())).collect();
		f.render_widget(Paragraph::new(lines), right);
		if inner.width >= logo_w + ICON_W + 2 + 50 {
			let x = right.x - ICON_W - 2;
			f.render_widget(
				Paragraph::new(icon()),
				Rect::new(x, inner.y, ICON_W, inner.height),
			);
		}
	}
}
