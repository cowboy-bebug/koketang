use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::{WAITING, dim, heading, key, key_hints, pad};
use crate::app::{App, Dialog};
use crate::input::LineInput;
use crate::rows::group_label;
use crate::state::Group;

const HELP: [(&str, &str); 22] = [
	("j k ↑ ↓", "move"),
	("enter", "attach"),
	("tab", "collapse or expand a group"),
	("ctrl-q", "detach back to kaninabe"),
	("n", "new session in this project, or global"),
	("A", "add a project"),
	("r", "rename"),
	("J K", "move a session or project"),
	("/", "filter by name, project or branch"),
	("s", "shell in the session's folder"),
	("v", "full diff against the base"),
	("p", "pause or resume"),
	("ctrl-d", "kill a session, or remove an empty project"),
	("d", "toggle the dashboard"),
	("o", "cycle dashboard sort"),
	("?", "this help"),
	("esc", "close a dialog or clear the filter"),
	("q", "quit (sessions keep running)"),
	("", ""),
	("●", "running"),
	("◆ ○", "waiting, idle"),
	("‖ …", "paused, starting"),
];

pub fn draw(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, size: Rect) {
	let Some(dialog) = &app.dialog else {
		return;
	};
	match dialog {
		Dialog::Help => {
			let lines: Vec<Line> = HELP
				.iter()
				.map(|(k, d)| {
					Line::from(vec![
						Span::styled(pad(k, 10), key()),
						Span::styled(d.to_string(), dim()),
					])
				})
				.collect();
			boxed(f, size, " help ", lines, None);
		}
		Dialog::NewSession { group, input } => {
			let title = match group {
				Group::Global => " new global session ".to_string(),
				g => format!(" new session in {} ", group_label(g, labels)),
			};
			input_box(
				f,
				size,
				&title,
				input,
				&[("enter", "create"), ("esc", "cancel")],
			);
		}
		Dialog::Rename { input, .. } => {
			input_box(
				f,
				size,
				" rename ",
				input,
				&[("enter", "rename"), ("esc", "cancel")],
			);
		}
		Dialog::AddProject { input } => {
			input_box(
				f,
				size,
				" add project ",
				input,
				&[("tab", "complete"), ("enter", "add"), ("esc", "cancel")],
			);
		}
		Dialog::ConfirmKill { id, plan } => {
			let Some(s) = app.state.session(*id) else {
				return;
			};
			let mut lines = vec![];
			match (&s.group, &s.branch) {
				(Group::Project(_), Some(branch)) => {
					lines.push(Line::raw("Stops Claude and removes the worktree."));
					if plan.uncommitted.is_empty() {
						lines.push(Line::styled("No uncommitted changes.", dim()));
					} else {
						lines.push(Line::styled(
							format!("{} uncommitted files will be lost", plan.uncommitted.len()),
							Style::new().fg(WAITING),
						));
						for path in plan.uncommitted.iter().take(6) {
							lines.push(Line::raw(format!("  {path}")));
						}
						if plan.uncommitted.len() > 6 {
							lines.push(Line::styled(
								format!("  and {} more", plan.uncommitted.len() - 6),
								dim(),
							));
						}
					}
					lines.push(Line::raw(if plan.keep_branch {
						format!("Branch {branch} is kept (it has unpushed commits).")
					} else {
						format!("Branch {branch} is deleted.")
					}));
				}
				_ => lines.push(Line::raw("Stops Claude. The transcript stays.")),
			}
			for w in &plan.warnings {
				lines.push(Line::styled(w.clone(), Style::new().fg(WAITING)));
			}
			lines.push(Line::raw(""));
			lines.push(key_hints(&[("y", "kill"), ("n", "cancel")]));
			boxed(f, size, &format!(" kill {}? ", s.name), lines, None);
		}
	}
}

const INPUT_WIDTH: usize = 56;

fn input_box(f: &mut Frame, size: Rect, title: &str, input: &LineInput, hints: &[(&str, &str)]) {
	let room = INPUT_WIDTH.min((size.width as usize).saturating_sub(4));
	let (shown, col) = input.visible(room);
	let lines = vec![Line::raw(shown), Line::raw(""), key_hints(hints)];
	boxed(f, size, title, lines, Some(col));
}

fn boxed(f: &mut Frame, size: Rect, title: &str, lines: Vec<Line<'static>>, cursor: Option<usize>) {
	let content_w = lines
		.iter()
		.map(Line::width)
		.max()
		.unwrap_or(0)
		.max(title.width());
	let w = (content_w as u16 + 4).clamp(44, 72).min(size.width);
	let h = (lines.len() as u16 + 2).min(size.height);
	if w < 3 || h < 3 {
		return;
	}
	let area = Rect::new(
		size.x + (size.width - w) / 2,
		size.y + (size.height - h) / 2,
		w,
		h,
	);
	f.render_widget(Clear, area);
	let block = Block::default()
		.borders(Borders::ALL)
		.border_style(dim())
		.title(Span::styled(title.to_string(), heading()));
	let inner = block.inner(area);
	f.render_widget(Paragraph::new(lines).block(block), area);
	if let Some(col) = cursor {
		let x = inner.x + col as u16;
		if x < inner.right() && inner.height > 0 {
			f.set_cursor_position((x, inner.y));
		}
	}
}
