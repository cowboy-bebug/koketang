use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::home::wrap;
use super::{bold, branch, cursor_line, dim, pad, pad_left, panel};
use crate::app::App;
use crate::cost;
use crate::format::{ago, now};
use crate::history::Killed;
use crate::rows::{self, Row};
use crate::transcript::Entry;

const COLUMNS: [(&str, usize); 6] = [
    ("NAME", 20),
    ("REPO", 14),
    ("BRANCH", 20),
    ("COST", 8),
    ("LIVED", 7),
    ("KILLED", 8),
];
const PREFIX: usize = 2;

pub fn draw(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, body: Rect) {
    if body.height == 0 {
        return;
    }
    let killed: Vec<&Killed> = app
        .visible_rows()
        .iter()
        .filter_map(|r| match r {
            Row::Killed(id) => app.killed(*id),
            _ => None,
        })
        .collect();
    let open = app.convo.and_then(|id| app.killed(id));
    let title = tabs(killed.len(), open);
    match open {
        Some(k) => draw_convo(f, app, k, body, title),
        None => draw_table(f, app, labels, &killed, body, title),
    }
}

fn tabs(count: usize, open: Option<&Killed>) -> Line<'static> {
    let tab = |label: String, on: bool| {
        if on {
            Span::styled(
                format!(" {label} "),
                super::heading().add_modifier(Modifier::REVERSED),
            )
        } else {
            Span::styled(format!(" {label} "), dim())
        }
    };
    let mut spans = vec![
        tab(format!("killed [{count}]"), open.is_none()),
        tab("conversation".into(), open.is_some()),
    ];
    if let Some(k) = open {
        spans.push(Span::styled("─ ", dim()));
        spans.push(Span::styled(k.name.clone(), super::title()));
        spans.push(Span::raw(" "));
    }
    Line::from(spans)
}

fn draw_table(
    f: &mut Frame,
    app: &App,
    labels: &HashMap<PathBuf, String>,
    killed: &[&Killed],
    area: Rect,
    title: Line<'static>,
) {
    let block = panel(title);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if killed.is_empty() {
        let note = if app.history.is_empty() {
            " No killed sessions yet. Killing a session with x keeps a record here."
        } else {
            " No killed sessions match the filter."
        };
        f.render_widget(Paragraph::new(Line::styled(note, dim())), inner);
        return;
    }
    let width = inner.width as usize;
    let fixed: usize = PREFIX + COLUMNS.iter().map(|(_, w)| w).sum::<usize>();
    let last_w = width.saturating_sub(fixed);
    let mut header = " ".repeat(PREFIX);
    for (label, w) in COLUMNS {
        let text = if label == "COST" {
            pad_left(label, w - 2) + "  "
        } else {
            pad(label, w)
        };
        header.push_str(&text);
    }
    header.push_str("LAST");
    let mut lines = vec![Line::styled(header, bold())];
    let room = (inner.height as usize).saturating_sub(1);
    let selected = app.selected_index();
    let offset = selected.map_or(0, |i| (i + 1).saturating_sub(room));
    let t = now();
    for (i, k) in killed.iter().enumerate().skip(offset).take(room) {
        let cells = [
            k.name.clone(),
            rows::group_label(&k.group, labels),
            k.branch.clone().unwrap_or_default(),
            k.cost.map(cost::format).unwrap_or_default(),
            ago(k.killed_at - k.created_at),
            ago(t - k.killed_at),
        ];
        let mut spans = vec![Span::raw(" ".repeat(PREFIX))];
        for (j, ((_, w), text)) in COLUMNS.iter().zip(cells).enumerate() {
            let fitted = if j == 3 {
                pad_left(&text, w - 2)
            } else {
                pad(&text, w - 2)
            } + "  ";
            let style = match j {
                2 => branch(),
                3 => dim(),
                _ => Style::new(),
            };
            spans.push(Span::styled(fitted, style));
        }
        let last = if k.last.is_empty() { "killed" } else { &k.last };
        spans.push(Span::raw(pad(last, last_w).trim_end().to_string()));
        let line = Line::from(spans);
        if Some(i) == selected && !app.tabs_focused {
            lines.push(cursor_line(line));
        } else {
            lines.push(line);
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn entry_lines(entry: &Entry, width: usize) -> Vec<Line<'static>> {
    let (lead, text, style) = match entry {
        Entry::Prompt(t) => ("❯ ", t.as_str(), bold()),
        Entry::Reply(t) => ("● ", t.as_str(), Style::new()),
        Entry::Tool(t) => ("· ", t.as_str(), dim()),
        Entry::Divider => return vec![Line::styled("── /clear ──", dim())],
    };
    let room = width.saturating_sub(2).max(1);
    let mut out = Vec::new();
    for (i, para) in text.lines().enumerate() {
        let wrapped = wrap(para, room);
        let pieces = if wrapped.is_empty() {
            vec![String::new()]
        } else {
            wrapped
        };
        for (j, piece) in pieces.into_iter().enumerate() {
            let prefix = if i == 0 && j == 0 { lead } else { "  " };
            out.push(Line::styled(format!("{prefix}{piece}"), style));
        }
    }
    out
}

pub fn convo_lines(entries: &[Entry], width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let joined = matches!(e, Entry::Tool(_))
            && matches!(entries.get(i.wrapping_sub(1)), Some(Entry::Tool(_)));
        if i > 0 && !joined {
            lines.push(Line::default());
        }
        lines.extend(entry_lines(e, width));
    }
    lines
}

fn draw_convo(f: &mut Frame, app: &App, k: &Killed, area: Rect, title: Line<'static>) {
    let block = panel(title);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let inner = Rect::new(
        inner.x + 1,
        inner.y,
        inner.width.saturating_sub(2),
        inner.height,
    );
    let lines = match app.transcripts.get(&k.id) {
        None => vec![Line::styled("loading…", dim())],
        Some(Err(e)) => vec![Line::styled(e.clone(), dim())],
        Some(Ok(entries)) if entries.is_empty() => {
            vec![Line::styled("this conversation is empty", dim())]
        }
        Some(Ok(entries)) => convo_lines(entries, inner.width as usize),
    };
    let height = inner.height as usize;
    let max = lines.len().saturating_sub(height);
    app.convo_max.set(max);
    let scroll = app.convo_scroll.min(max);
    let shown: Vec<Line> = lines.into_iter().skip(scroll).take(height).collect();
    f.render_widget(Paragraph::new(shown), inner);
}
