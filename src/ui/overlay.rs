use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::{IN_PLACE, IN_PLACE_NAME, Palette, WAITING, bold, dim, key, key_hints, pad, pad_left};
use crate::app::{App, Dialog, NO_GROUP, PICKER_ROWS, TodoTarget};
use crate::format::truncate;
use crate::input::LineInput;
use crate::keys::{self, Action};
use crate::picker;
use crate::rows::group_label;
use crate::state::Group;

type Rows = Vec<(String, &'static str)>;
type Section = (&'static str, Rows);

fn rows(fixed: &[(&str, &'static str)]) -> Rows {
    fixed.iter().map(|(k, d)| (k.to_string(), *d)).collect()
}

fn table(section: keys::Section, extra: &[(&str, &'static str)]) -> Rows {
    keys::help(section).chain(rows(extra)).collect()
}

fn left() -> [Section; 2] {
    [
        (
            "Navigate",
            rows(&[
                ("j k ↑ ↓", "move, k at top for tabs"),
                ("enter l", "attach, or open todos"),
                ("h", "collapse, go up, or back"),
                ("tab", "fold, or a session's git"),
                ("shift-tab", "fold or unfold all"),
                ("gg G", "jump to top or bottom"),
            ])
            .into_iter()
            .chain(table(
                keys::Section::Navigate,
                &[
                    ("h l enter", "sort, on a table header"),
                    ("esc", "close dialog, clear filter"),
                ],
            ))
            .collect(),
        ),
        (
            "Sessions",
            table(
                keys::Section::Sessions,
                &[
                    ("alt-j k", "move up or down"),
                    ("ctrl-q", "detach, or back to last"),
                ],
            ),
        ),
    ]
}

fn right() -> [Section; 4] {
    [
        ("Projects", table(keys::Section::Projects, &[])),
        (
            "Git view",
            rows(&[
                ("tab", "fold a section"),
                ("J K", "scroll the detail"),
                ("enter", "open in your pager"),
            ]),
        ),
        (
            "Killed",
            vec![
                ("tab".to_string(), "show the conversation"),
                (keys::label(Action::Kill), "delete forever"),
                ("j k J K".to_string(), "scroll it, by 1 or 10"),
            ],
        ),
        (
            "General",
            table(
                keys::Section::General,
                &[
                    ("alt-n", "capture a todo, anywhere"),
                    ("shift-↑ ↓", "scroll (inside a session)"),
                    ("ctrl-c", "quit right away"),
                ],
            ),
        ),
    ]
}

const KEY_GAP: usize = 2;
const MAX_COLUMN_GAP: usize = 6;
const MIN_COLUMN_GAP: usize = 2;

fn help_column(sections: &[Section]) -> Vec<Line<'static>> {
    let rows = || sections.iter().flat_map(|(_, r)| r);
    let key_w = rows().map(|(k, _)| k.width()).max().unwrap_or(0);
    let desc_w = rows().map(|(_, d)| d.width()).max().unwrap_or(0);
    let col_w = key_w + KEY_GAP + desc_w;
    let mut lines = Vec::new();
    for (i, (title, rows)) in sections.iter().enumerate() {
        if i > 0 {
            lines.push(Line::default());
        }
        let rule = "─".repeat(col_w.saturating_sub(title.width() + 1));
        lines.push(Line::from(vec![
            Span::styled(title.to_string(), super::title()),
            Span::styled(format!(" {rule}"), dim()),
        ]));
        for (k, d) in rows {
            lines.push(Line::from(vec![
                Span::styled(pad_left(k, key_w), key()),
                Span::raw(" ".repeat(KEY_GAP)),
                Span::raw(d.to_string()),
            ]));
        }
    }
    lines
}

fn draw_help(f: &mut Frame, size: Rect) -> Option<Rect> {
    let left = help_column(&left());
    let right = help_column(&right());
    let width = |lines: &[Line]| lines.iter().map(Line::width).max().unwrap_or(0);
    let (left_w, right_w) = (width(&left), width(&right));
    let spare = (size.width as usize).saturating_sub(2 + left_w + right_w);
    let (mut lines, hpad) = if spare >= MIN_COLUMN_GAP + 2 {
        let hpad = if spare >= MAX_COLUMN_GAP + 4 { 2 } else { 1 };
        let gap = (spare - 2 * hpad).min(MAX_COLUMN_GAP);
        let rows = (0..left.len().max(right.len()))
            .map(|i| {
                let mut spans = left.get(i).cloned().unwrap_or_default().spans;
                let w: usize = spans.iter().map(|s| s.width()).sum();
                spans.push(Span::raw(" ".repeat(left_w + gap - w)));
                spans.extend(right.get(i).cloned().unwrap_or_default().spans);
                Line::from(spans)
            })
            .collect::<Vec<_>>();
        (rows, hpad)
    } else {
        let rows = left.into_iter().chain([Line::default()]).chain(right);
        (rows.collect(), 1)
    };
    let content_w = width(&lines);
    if lines.len() + 2 + 4 <= size.height as usize {
        let hint = "press any key to close";
        let indent = content_w.saturating_sub(hint.width()) / 2;
        lines.push(Line::default());
        lines.push(Line::styled(format!("{}{hint}", " ".repeat(indent)), dim()));
    }
    let vpad = if lines.len() + 4 > size.height as usize {
        0
    } else {
        1
    };
    let w = ((content_w + 2 + 2 * hpad) as u16).min(size.width);
    let h = (lines.len() as u16 + 2 + 2 * vpad).min(size.height);
    if w < 3 || h < 3 {
        return None;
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
        .border_style(Style::new().fg(Color::Cyan))
        .padding(Padding::new(hpad as u16, hpad as u16, vpad, vpad))
        .title(pill("help", Color::Cyan));
    f.render_widget(Paragraph::new(lines).block(block), area);
    Some(area)
}

fn pill(title: &str, accent: Color) -> Span<'static> {
    let style = if matches!(accent, Color::Red | Color::Magenta) {
        bold().fg(accent)
    } else {
        super::heading()
    };
    Span::styled(
        format!(" {} ", title.trim()),
        style.add_modifier(Modifier::REVERSED),
    )
}

pub fn draw(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, size: Rect) {
    let Some(dialog) = &app.dialog else {
        return;
    };
    fade(f.buffer_mut(), size, backdrop(app.palette));
    let area = match dialog {
        Dialog::Help => draw_help(f, size),
        Dialog::NewSession {
            group,
            input,
            in_place,
            ..
        } => {
            if matches!(group, Group::Global) {
                input_box(
                    f,
                    size,
                    " new global session ",
                    input,
                    &[("enter", "create"), ("esc", "cancel")],
                )
            } else {
                let sharing: Vec<&str> = app
                    .state
                    .sessions
                    .iter()
                    .filter(|s| s.in_place() && s.group == *group)
                    .map(|s| s.name.as_str())
                    .collect();
                draw_new_in_project(
                    f,
                    size,
                    &group_label(group, labels),
                    input,
                    *in_place,
                    &sharing,
                )
            }
        }
        Dialog::Todo { target, input } => {
            let title = match target {
                TodoTarget::New { .. } => "new todo",
                TodoTarget::Edit(_) => "edit todo",
            };
            draw_draft(f, size, title, input)
        }
        Dialog::DeleteTodo(id) => {
            let Some(t) = app.todo(*id) else {
                return;
            };
            let mut hints = key_hints(&[("y", "delete"), ("n", "cancel")]);
            hints.spans[1].style = bold().fg(Color::Red);
            let lines = vec![
                Line::raw(truncate(t.title(), INPUT_WIDTH)),
                Line::raw(""),
                Line::styled("Gone for good, d marks it done instead.", dim()),
                Line::raw(""),
                hints,
            ];
            boxed(
                f,
                size,
                " delete todo? ",
                lines,
                None,
                Color::Red,
                BorderType::Plain,
            )
        }
        Dialog::Rename { input, .. } => input_box(
            f,
            size,
            " rename ",
            input,
            &[("enter", "rename"), ("esc", "cancel")],
        ),
        Dialog::AddProject {
            input,
            selected,
            group,
        } => draw_picker(f, app, size, input, *selected, group.as_deref()),
        Dialog::NewGroup { input, .. } => input_box(
            f,
            size,
            " new group ",
            input,
            &[("enter", "create"), ("esc", "cancel")],
        ),
        Dialog::RenameGroup { input, .. } => input_box(
            f,
            size,
            " rename group ",
            input,
            &[("enter", "rename"), ("esc", "cancel")],
        ),
        Dialog::MoveProject {
            path,
            input,
            selected,
        } => draw_group_picker(f, app, labels, size, path, input, *selected),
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
            let mut hints = key_hints(&[("y", "kill"), ("n", "cancel")]);
            hints.spans[1].style = bold().fg(Color::Red);
            lines.push(hints);
            boxed(
                f,
                size,
                &format!(" kill {}? ", s.name),
                lines,
                None,
                Color::Red,
                BorderType::Plain,
            )
        }
        Dialog::DeleteRecord { id, input } => {
            let Some(k) = app.killed(*id) else {
                return;
            };
            draw_delete(f, size, &k.name, input)
        }
    };
    if let Some(area) = area {
        lift(f.buffer_mut(), area, size, app.palette);
    }
}

fn backdrop(palette: Option<Palette>) -> Color {
    palette.map_or(dim().fg.unwrap_or(Color::DarkGray), |p| p.backdrop)
}

fn lift(buf: &mut Buffer, area: Rect, size: Rect, palette: Option<Palette>) {
    if let Some(p) = palette {
        buf.set_style(area, Style::new().bg(p.popup));
        shadow(buf, area, size, p.shadow);
    }
}

pub fn draft_dialog(f: &mut Frame, title: &str, input: &LineInput, palette: Option<Palette>) {
    let size = f.area();
    fade(f.buffer_mut(), size, backdrop(palette));
    if let Some(area) = draw_draft(f, size, title, input) {
        lift(f.buffer_mut(), area, size, palette);
    }
}

fn fade(buf: &mut Buffer, area: Rect, fg: Color) {
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            cell.fg = fg;
            cell.bg = Color::Reset;
            cell.modifier = Modifier::empty();
        }
    }
}

fn shadow(buf: &mut Buffer, popup: Rect, size: Rect, bg: Color) {
    let right = Rect::new(popup.right(), popup.y + 1, 2, popup.height);
    let below = Rect::new(popup.x + 2, popup.bottom(), popup.width, 1);
    for r in [right, below] {
        buf.set_style(r.intersection(size), Style::new().bg(bg));
    }
}

const INPUT_WIDTH: usize = 56;

fn input_box(
    f: &mut Frame,
    size: Rect,
    title: &str,
    input: &LineInput,
    hints: &[(&str, &str)],
) -> Option<Rect> {
    let room = INPUT_WIDTH.min((size.width as usize).saturating_sub(4));
    let (shown, col) = input.visible(room);
    let lines = vec![Line::raw(shown), Line::raw(""), key_hints(hints)];
    boxed(
        f,
        size,
        title,
        lines,
        Some((0, col)),
        Color::Cyan,
        BorderType::Plain,
    )
}

const DRAFT_ROWS: usize = 8;
const DRAFT_PLACEHOLDER: &str = "what did you notice?";

fn draw_draft(f: &mut Frame, size: Rect, title: &str, input: &LineInput) -> Option<Rect> {
    let rows = input.wrapped(INPUT_WIDTH).0.len().clamp(1, DRAFT_ROWS) as u16;
    let hints = key_hints(&super::DRAFT_HINTS).width().max(INPUT_WIDTH);
    let w = (hints as u16 + 6).min(size.width);
    let h = (rows + 6).min(size.height);
    if w < 10 || h < 7 {
        return None;
    }
    let area = Rect::new(
        size.x + (size.width - w) / 2,
        size.y + (size.height - h) / 2,
        w,
        h,
    );
    draft_panel(f, area, title, input);
    Some(area)
}

// The cursor is drawn as a reversed cell because some popup backgrounds hide
// the terminal's own.
fn draft_panel(f: &mut Frame, area: Rect, title: &str, input: &LineInput) {
    f.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(Color::Cyan))
        .padding(Padding::new(2, 2, 1, 1))
        .title(pill(
            &truncate(title, area.width.saturating_sub(4) as usize),
            Color::Cyan,
        ));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height < 3 {
        return;
    }
    let room = inner.height as usize - 2;
    let (mut lines, (row, col)) = super::draft_rows(input, inner.width as usize, room);
    if input.text.is_empty() {
        lines = vec![Line::styled(DRAFT_PLACEHOLDER, dim())];
    }
    lines.resize(room, Line::default());
    lines.push(Line::default());
    lines.push(key_hints(&super::DRAFT_HINTS));
    f.render_widget(Paragraph::new(lines), inner);
    let at = (inner.x + col as u16, inner.y + row as u16);
    if inner.contains(at.into()) {
        f.buffer_mut()[at].modifier.insert(Modifier::REVERSED);
    }
}

fn draw_new_in_project(
    f: &mut Frame,
    size: Rect,
    project: &str,
    input: &LineInput,
    in_place: bool,
    sharing: &[&str],
) -> Option<Rect> {
    let accent = if in_place {
        Color::Magenta
    } else {
        Color::Cyan
    };
    let room = INPUT_WIDTH.min((size.width as usize).saturating_sub(4));
    let (shown, col) = input.visible(room);
    let tab = |label: &str, on: bool, color: Color| {
        let style = if on {
            bold().fg(color).add_modifier(Modifier::REVERSED)
        } else {
            dim()
        };
        Span::styled(format!(" {label} "), style)
    };
    let (what, how, kill) = if in_place {
        (
            "Works directly in the project folder.",
            "Uses whatever branch is checked out there.",
            "Killing it leaves the folder as is.",
        )
    } else {
        (
            "Gets its own branch and folder.",
            "Safe to run alongside other sessions.",
            "Killing it removes the folder.",
        )
    };
    let last = match sharing {
        _ if !in_place => Line::raw(format!(" {kill}")),
        [] => Line::raw(format!(" {kill}")),
        [name] => Line::styled(
            format!(" {} is already working here.", truncate(name, 32)),
            Style::new().fg(WAITING),
        ),
        many => Line::styled(
            format!(" {} sessions are already working here.", many.len()),
            Style::new().fg(WAITING),
        ),
    };
    let lines = vec![
        Line::raw(shown),
        Line::raw(""),
        Line::from(vec![
            tab("worktree", !in_place, Color::Cyan),
            Span::raw("  "),
            tab(
                &format!("{IN_PLACE} {IN_PLACE_NAME}"),
                in_place,
                Color::Magenta,
            ),
        ]),
        Line::raw(format!(" {what}")),
        Line::raw(format!(" {how}")),
        last,
        Line::raw(""),
        key_hints(&[("enter", "create"), ("tab", "switch"), ("esc", "cancel")]),
    ];
    boxed(
        f,
        size,
        &format!(" new session in {project} "),
        lines,
        Some((0, col)),
        accent,
        BorderType::Plain,
    )
}

fn draw_delete(f: &mut Frame, size: Rect, name: &str, input: &LineInput) -> Option<Rect> {
    let red = bold().fg(Color::Red);
    let (shown, col) = input.visible(INPUT_WIDTH.min((size.width as usize).saturating_sub(8)));
    let mut hints = key_hints(&[("enter", "delete"), ("esc", "cancel")]);
    hints.spans[1].style = red;
    let lines = vec![
        Line::from(vec![
            Span::raw("Deletes the record of "),
            Span::styled(name.to_string(), bold()),
            Span::raw(" from koketang."),
        ]),
        Line::raw("This can't be undone."),
        Line::default(),
        Line::from(vec![
            Span::styled("Gone", red),
            Span::raw("   name, repo, branch, cost, conversation link"),
        ]),
        Line::from(vec![
            Span::styled("Kept", bold().fg(Color::Green)),
            Span::raw("   Claude's transcript, the all-time cost"),
        ]),
        Line::default(),
        Line::from(vec![
            Span::raw("type "),
            Span::styled("delete", red),
            Span::raw(" to confirm"),
        ]),
        Line::raw(shown),
        Line::default(),
        hints,
    ];
    boxed(
        f,
        size,
        " delete forever ",
        lines,
        Some((7, col)),
        Color::Red,
        BorderType::Double,
    )
}

const PICKER_WIDTH: usize = 64;

fn keep_end(s: &str, width: usize) -> (String, usize) {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= width || width == 0 {
        return (s.to_string(), 0);
    }
    let skipped = chars.len() - (width - 1);
    (
        format!("…{}", chars[skipped..].iter().collect::<String>()),
        skipped,
    )
}

fn draw_picker(
    f: &mut Frame,
    app: &App,
    size: Rect,
    input: &LineInput,
    selected: usize,
    group: Option<&str>,
) -> Option<Rect> {
    let room = PICKER_WIDTH.min((size.width as usize).saturating_sub(4));
    let (shown, col) = input.visible(room);
    let matches = app.picker_matches(&input.text);
    let mut lines = vec![Line::raw(pad(&shown, room)), Line::default()];
    if matches.is_empty() {
        let note = if app.scanning {
            format!("{} scanning…", super::spinner(app))
        } else {
            "no matching repos, enter adds the typed path".to_string()
        };
        lines.push(Line::styled(pad(&note, room), dim()));
    }
    for (i, m) in matches.iter().enumerate() {
        let (shown, skipped) = keep_end(&m.path, room.saturating_sub(2));
        let text = pad(&format!("  {shown}"), room);
        let base = if m.added { dim() } else { Style::new() };
        let hits = picker::score(input.text.trim(), &m.path)
            .map(|(_, p)| p)
            .unwrap_or_default();
        let original = |j: usize| match (j.checked_sub(2), skipped) {
            (Some(k), 0) => Some(k),
            (Some(k), n) if k > 0 => Some(n + k - 1),
            _ => None,
        };
        let spans = text
            .chars()
            .enumerate()
            .map(|(j, c)| {
                let hit = original(j).is_some_and(|k| hits.contains(&k));
                Span::styled(c.to_string(), if hit { key() } else { base })
            })
            .collect::<Vec<_>>();
        let line = Line::from(spans);
        lines.push(if i == selected {
            super::cursor_line(line)
        } else {
            line
        });
    }
    for _ in matches.len().max(1)..PICKER_ROWS {
        lines.push(Line::default());
    }
    lines.push(Line::default());
    lines.push(key_hints(&[
        ("ctrl-j k", "select"),
        ("tab", "copy"),
        ("enter", "add"),
        ("esc", "cancel"),
    ]));
    let title = match group {
        Some(g) => format!(" add project to {g}/ "),
        None => " add project ".to_string(),
    };
    boxed(
        f,
        size,
        &title,
        lines,
        Some((0, col)),
        Color::Cyan,
        BorderType::Plain,
    )
}

fn draw_group_picker(
    f: &mut Frame,
    app: &App,
    labels: &HashMap<PathBuf, String>,
    size: Rect,
    path: &std::path::Path,
    input: &LineInput,
    selected: usize,
) -> Option<Rect> {
    let room = INPUT_WIDTH.min((size.width as usize).saturating_sub(4));
    let (shown, col) = input.visible(room);
    let choices = app.group_choices(path, &input.text);
    let mut lines = vec![Line::raw(pad(&shown, room)), Line::default()];
    if choices.is_empty() {
        lines.push(Line::styled(pad("no matching groups", room), dim()));
    }
    for (i, c) in choices.iter().enumerate() {
        let line = match c {
            Some(g) => Line::raw(pad(&format!("  {g}/"), room)),
            None => Line::styled(pad(&format!("  {NO_GROUP}"), room), dim()),
        };
        lines.push(if i == selected {
            super::cursor_line(line)
        } else {
            line
        });
    }
    lines.push(Line::default());
    lines.push(key_hints(&[
        ("ctrl-j k", "select"),
        ("enter", "move"),
        ("esc", "cancel"),
    ]));
    let project = group_label(&Group::Project(path.to_path_buf()), labels);
    boxed(
        f,
        size,
        &format!(" move {project} to "),
        lines,
        Some((0, col)),
        Color::Cyan,
        BorderType::Plain,
    )
}

fn boxed(
    f: &mut Frame,
    size: Rect,
    title: &str,
    lines: Vec<Line<'static>>,
    cursor: Option<(usize, usize)>,
    accent: Color,
    border: BorderType,
) -> Option<Rect> {
    let content_w = lines
        .iter()
        .map(Line::width)
        .max()
        .unwrap_or(0)
        .max(title.width());
    let w = (content_w as u16 + 6).clamp(44, 74).min(size.width);
    let h = (lines.len() as u16 + 4).min(size.height);
    if w < 3 || h < 3 {
        return None;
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
        .border_type(border)
        .border_style(Style::new().fg(accent))
        .padding(Padding::new(2, 2, 1, 1))
        .title(pill(title, accent));
    let inner = block.inner(area);
    f.render_widget(Paragraph::new(lines).block(block), area);
    if let Some((row, col)) = cursor {
        let x = inner.x + col as u16;
        if x < inner.right() && (row as u16) < inner.height {
            f.set_cursor_position((x, inner.y + row as u16));
        }
    }
    Some(area)
}
