use std::collections::HashMap;
use std::path::PathBuf;

use ansi_to_tui::IntoText;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::Paragraph;

use super::{
    GUTTER, IN_PLACE, IN_PLACE_NAME, Tab, WAITING, branch, context_style, cursor_line, diff_spans,
    dim, heading, in_place, key, list_width, model, name, pad, pad_left, panel, pr, session_glyph,
    subject, tab_spans, title, titled,
};
use crate::app::{App, Selection, TodoRow};
use crate::cost;
use crate::format::{ago, now, truncate};
use crate::git::GitStatus;
use crate::git_view::{self, GitRow, Section};
use crate::lifecycle::worktree_missing;
use crate::rows::{self, Row};
use crate::state::Group;
use crate::status::last_line;
use crate::todo::Stage;
use unicode_width::UnicodeWidthStr;

const AGO_WIDTH: usize = 4;
const NEST: &str = "  ";
const COST_WIDTH: usize = 6;
const TODO_MARK: &str = "□";
const TODO_COUNT: &str = "✎";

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
        list_width(body.width)
    } else {
        body.width
    }
    .min(body.width);
    let rows = app.visible_rows();
    let gaps = (0..rows.len()).filter(|&i| gap_before(&rows, i)).count();
    let wanted = (rows.len() + gaps) as u16 + 2;
    let list_h = if empty || wanted + DETAILS_MIN > body.height {
        body.height
    } else {
        wanted
    };
    if preview.is_none() && app.todo_view.is_some() {
        let content = Rect::new(
            body.x + 2,
            body.y + 1,
            body.width.saturating_sub(4),
            body.height.saturating_sub(2),
        );
        draw_preview(f, app, labels, body, content);
        return;
    }
    let list = Rect::new(body.x, body.y, list_w, list_h);
    let n = app.state.sessions.len().to_string();
    let block = panel(titled("sessions", Some(&n)));
    let inner = block.inner(list);
    f.render_widget(block, list);
    draw_list(f, app, inner);
    if list_h < body.height {
        let details = Rect::new(body.x, body.y + list_h, list_w, body.height - list_h);
        draw_details(f, app, labels, details);
    }
    if let Some(content) = preview {
        let outer = Rect::new(
            body.x + list_w + GUTTER,
            body.y,
            body.width.saturating_sub(list_w + GUTTER),
            body.height,
        );
        draw_preview(f, app, labels, outer, content);
    }
}

const DETAILS_MIN: u16 = 8;
const LABEL_W: usize = 9;

fn fact(label: &str, value: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![Span::styled(pad(label, LABEL_W), super::label())];
    spans.extend(value);
    Line::from(spans)
}

pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let w = UnicodeWidthStr::width(word);
        let used = UnicodeWidthStr::width(current.as_str());
        if !current.is_empty() && used + 1 + w > width {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn draw_details(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, area: Rect) {
    let (title, lines) = match &app.selection {
        Some(Selection::Session(id)) => match app.state.session(*id) {
            Some(s) => (s.name.clone(), session_facts(app, labels, s, area.width)),
            None => (String::new(), vec![]),
        },
        Some(Selection::Heading(g)) => {
            let n = app.state.sessions_in(g).count();
            let mut lines = vec![fact("sessions", vec![Span::raw(n.to_string())])];
            let open = app.open_todos(g);
            if open > 0 {
                lines.push(fact("todos", vec![Span::raw(open.to_string())]));
            }
            if let Group::Project(p) = g {
                lines.push(fact("path", vec![Span::raw(app.tilde_path(p))]));
            }
            (rows::group_label(g, labels), lines)
        }
        Some(Selection::ProjectGroup(name)) => {
            let (projects, sessions) = group_counts(app, name);
            let lines = vec![
                fact("projects", vec![Span::raw(projects.to_string())]),
                fact("sessions", vec![Span::raw(sessions.to_string())]),
            ];
            (format!("{name}/"), lines)
        }
        Some(Selection::Killed(_)) | None => (String::new(), vec![]),
    };
    let block = panel(titled(&title, None));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let inner = Rect::new(
        inner.x + 1,
        inner.y,
        inner.width.saturating_sub(2),
        inner.height,
    );
    f.render_widget(Paragraph::new(lines), inner);
}

fn group_counts(app: &App, name: &str) -> (usize, usize) {
    let projects: Vec<Group> = app
        .state
        .projects_in(Some(name))
        .map(|p| Group::Project(p.path.clone()))
        .collect();
    let sessions = app
        .state
        .sessions
        .iter()
        .filter(|s| projects.contains(&s.group))
        .count();
    (projects.len(), sessions)
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn session_facts(
    app: &App,
    labels: &HashMap<PathBuf, String>,
    s: &crate::state::Session,
    width: u16,
) -> Vec<Line<'static>> {
    let room = (width as usize).saturating_sub(LABEL_W + 4);
    let mut lines = vec![fact(
        "project",
        vec![Span::raw(rows::group_label(&s.group, labels))],
    )];
    if let Some(t) = app.started_todo(s.id) {
        lines.push(fact("todo", vec![Span::raw(truncate(t.title(), room))]));
    }
    if let Some(b) = &s.branch {
        lines.push(fact(
            "branch",
            vec![Span::styled(truncate(b, room), branch())],
        ));
    } else if s.in_place() {
        lines.push(fact(
            "branch",
            vec![Span::styled(
                format!("{IN_PLACE} {IN_PLACE_NAME}"),
                in_place(),
            )],
        ));
    }
    let diff = diff_spans(app.stats.get(&s.id));
    if !diff.is_empty() {
        lines.push(fact("diff", diff));
    }
    if let Some(p) = app.prs.get(&s.id) {
        lines.push(fact("PR", vec![Span::styled(p.clone(), pr())]));
    }
    if let Some(u) = app.usage.get(&s.id) {
        let mut v = Vec::new();
        if let Some(m) = &u.model {
            v.push(Span::styled(m.clone(), model()));
        }
        if let Some(p) = u.context_pct {
            if !v.is_empty() {
                v.push(Span::styled(" · ", dim()));
            }
            v.push(Span::styled(format!("{p}% ctx"), context_style(p)));
        }
        if !v.is_empty() {
            lines.push(fact("model", v));
        }
    }
    if let Some(c) = app.costs.get(&s.id) {
        lines.push(fact("cost", vec![Span::raw(cost::format(*c))]));
    }
    let t = now();
    lines.push(fact(
        "age",
        vec![
            Span::raw(ago(t - s.created_at)),
            Span::styled("  active ", super::label()),
            Span::raw(ago(t - rows::active_at(s, &app.statuses))),
        ],
    ));
    let last = last_line(s.paused, app.statuses.get(&s.id));
    if !last.is_empty() {
        for (i, l) in wrap(&last, room).into_iter().enumerate() {
            let label = if i == 0 { "last" } else { "" };
            lines.push(fact(label, vec![Span::raw(l)]));
        }
    }
    lines
}

fn draw_list(f: &mut Frame, app: &App, area: Rect) {
    let rows = app.visible_rows();
    let height = area.height as usize;
    let selected = app.selected_index();
    let width = area.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    let mut selected_line = 0;
    for (i, row) in rows.iter().enumerate() {
        if gap_before(&rows, i) {
            lines.push(Line::default());
        }
        let line = row_line(app, row, width);
        if Some(i) == selected {
            selected_line = lines.len();
            if !app.tabs_focused && app.git.is_none() && app.todo_view.is_none() {
                lines.push(cursor_line(line));
                continue;
            }
        }
        lines.push(line);
    }
    let offset = (selected_line + 1).saturating_sub(height);
    let lines: Vec<Line> = lines.into_iter().skip(offset).take(height).collect();
    f.render_widget(Paragraph::new(lines), area);
}

fn gap_before(rows: &[Row], i: usize) -> bool {
    let Some(prev) = i.checked_sub(1).map(|p| &rows[p]) else {
        return false;
    };
    match rows.get(i) {
        Some(Row::ProjectGroup { .. }) => true,
        Some(Row::Heading { .. }) => {
            !matches!(prev, Row::Heading { .. } | Row::ProjectGroup { .. })
        }
        _ => false,
    }
}

fn row_line(app: &App, row: &Row, width: usize) -> Line<'static> {
    match row {
        Row::Killed(_) => Line::default(),
        Row::Placeholder => Line::styled(" n start a session  ·  A add a project", dim()),
        Row::ProjectGroup {
            name,
            collapsed,
            projects,
        } => {
            let chevron = if *collapsed { '▸' } else { '▾' };
            let head = format!(" {chevron} {name}/");
            if !*collapsed {
                return Line::styled(pad(&head, width), heading());
            }
            let count = format!("  {}", plural(*projects, "project"));
            let room = width.saturating_sub(UnicodeWidthStr::width(head.as_str()));
            Line::from(vec![
                Span::styled(head, heading()),
                Span::styled(pad(&count, room), dim()),
            ])
        }
        Row::Heading {
            group,
            label,
            collapsed,
            nested,
        } => {
            let chevron = if *collapsed { '▸' } else { '▾' };
            let indent = if *nested { NEST } else { "" };
            let head = format!(" {indent}{chevron} {label}");
            let open = app.open_todos(group);
            if open == 0 {
                return Line::styled(pad(&head, width), title());
            }
            let badge = format!("{TODO_COUNT} {open}");
            let room = width.saturating_sub(UnicodeWidthStr::width(badge.as_str()) + 1);
            Line::from(vec![
                Span::styled(pad(&head, room), title()),
                Span::raw(" "),
                Span::styled(badge, dim()),
            ])
        }
        Row::Session(id) => {
            let Some(s) = app.state.session(*id) else {
                return Line::default();
            };
            let (glyph, gstyle) = session_glyph(app, s);
            let indent = match &s.group {
                Group::Project(p) if app.state.group_of(p).is_some() => NEST,
                _ => "",
            };
            let name_w =
                width.saturating_sub(5 + indent.len() + 1 + COST_WIDTH + 1 + AGO_WIDTH + 1);
            let (age, age_style) = if worktree_missing(s) {
                ("gone".to_string(), Style::new().fg(WAITING))
            } else {
                (ago(now() - rows::active_at(s, &app.statuses)), Style::new())
            };
            let cost = app
                .costs
                .get(id)
                .map(|c| cost::format(*c))
                .unwrap_or_default();
            let mark = if s.in_place() { IN_PLACE } else { " " };
            Line::from(vec![
                Span::raw(" "),
                Span::raw(indent),
                Span::styled(mark, in_place()),
                Span::raw(" "),
                Span::styled(glyph, gstyle),
                Span::raw(" "),
                Span::styled(pad(&s.name, name_w), name()),
                Span::raw(" "),
                Span::styled(pad_left(&cost, COST_WIDTH), dim()),
                Span::raw(" "),
                Span::styled(pad_left(&age, AGO_WIDTH), age_style),
            ])
        }
    }
}

fn title_line(parts: Vec<Vec<Span<'static>>>) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, part) in parts.into_iter().filter(|p| !p.is_empty()).enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ─ ", dim()));
        }
        spans.extend(part);
    }
    spans.push(Span::raw(" "));
    Line::from(spans)
}

fn draw_heading_preview(f: &mut Frame, app: &App, group: &Group, content: Rect) {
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
    let mut hints = vec![("tab", toggle), ("n", "new session"), ("t", "todos")];
    if matches!(group, Group::Project(_)) {
        hints.push(("alt-j k", "move"));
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

fn draw_group_preview(f: &mut Frame, app: &App, name: &str, content: Rect) {
    let (projects, sessions) = group_counts(app, name);
    let toggle = if app.folded_groups.contains(name) {
        "expand"
    } else {
        "collapse"
    };
    let hints = [
        ("tab", toggle),
        ("N", "new group"),
        ("r", "rename"),
        ("alt-j k", "move"),
    ];
    let mut keys = Vec::new();
    for (i, (k, d)) in hints.into_iter().enumerate() {
        if i > 0 {
            keys.push(Span::styled("  ·  ", dim()));
        }
        keys.push(Span::styled(k, key()));
        keys.push(Span::raw(format!(" {d}")));
    }
    let lines = vec![
        Line::styled(
            format!(
                "{} · {}",
                plural(projects, "project"),
                plural(sessions, "session")
            ),
            dim(),
        ),
        Line::default(),
        Line::from(keys),
    ];
    f.render_widget(Paragraph::new(lines), content);
}

fn draw_preview(
    f: &mut Frame,
    app: &App,
    labels: &HashMap<PathBuf, String>,
    outer: Rect,
    content: Rect,
) {
    if let Some(view) = &app.todo_view {
        let mut spans = match app.selected_session() {
            Some(_) => tab_spans(
                &[
                    Tab::new("preview", false),
                    Tab::new("git", false),
                    Tab::new("todos", true),
                ],
                false,
            ),
            None => tab_spans(&[Tab::new("todos", true)], false),
        };
        spans.extend(subject(Span::styled(
            rows::group_label(&view.group, labels),
            title(),
        )));
        f.render_widget(panel(Line::from(spans)), outer);
        draw_todos(f, app, content);
        return;
    }
    if let Some(Selection::ProjectGroup(name)) = &app.selection {
        let title = title_line(vec![vec![Span::styled(format!("{name}/"), heading())]]);
        f.render_widget(panel(title), outer);
        draw_group_preview(f, app, name, content);
        return;
    }
    if let Some(Selection::Heading(g)) = &app.selection {
        let title = title_line(vec![vec![Span::styled(
            rows::group_label(g, labels),
            title(),
        )]]);
        f.render_widget(panel(title), outer);
        draw_heading_preview(f, app, g, content);
        return;
    }
    let Some(s) = app.selected_session() else {
        f.render_widget(panel(Line::default()), outer);
        return;
    };
    let git_open = app.git.as_ref().is_some_and(|g| g.id == s.id);
    let mut spans = tab_spans(
        &[Tab::new("preview", !git_open), Tab::new("git", git_open)],
        false,
    );
    spans.extend(subject(Span::styled(s.name.clone(), title())));
    let title = Line::from(spans);
    f.render_widget(panel(title), outer);
    if git_open {
        draw_git(f, app, content);
        return;
    }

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

fn git_row(app: &App, status: &GitStatus, row: &GitRow) -> Line<'static> {
    match row {
        GitRow::Head => {
            let subject = status
                .commits
                .first()
                .map(|c| c.subject.clone())
                .unwrap_or_default();
            Line::from(vec![
                Span::styled("Head:  ", super::label()),
                Span::styled(status.branch.clone(), branch().add_modifier(Modifier::BOLD)),
                Span::raw(format!("  {subject}")),
            ])
        }
        GitRow::Base => Line::from(vec![
            Span::styled("Base:  ", super::label()),
            Span::styled(status.base.clone(), branch()),
            Span::styled(format!("  {} ahead", status.ahead), dim()),
        ]),
        GitRow::Blank => Line::default(),
        GitRow::Heading(section, n) => {
            let chevron = match &app.git {
                Some(v) if v.collapsed.contains(section) => '▸',
                _ => '▾',
            };
            let label = match section {
                Section::Untracked => "Untracked files",
                Section::Changes => "Changes",
                Section::Commits => "Recent commits",
            };
            Line::styled(format!("{chevron} {label} ({n})"), title())
        }
        GitRow::Untracked(p) => Line::raw(format!("    {p}")),
        GitRow::Change(c) => Line::from(vec![
            Span::raw("    "),
            Span::styled(c.code.clone(), pr()),
            Span::raw(format!(" {}", c.path)),
        ]),
        GitRow::Commit(c) => Line::from(vec![
            Span::raw("    "),
            Span::styled(
                c.hash.clone(),
                Style::new().fg(ratatui::style::Color::Yellow),
            ),
            Span::raw(" "),
            if c.ahead {
                Span::raw(c.subject.clone())
            } else {
                Span::styled(c.subject.clone(), dim())
            },
        ]),
        GitRow::Divider => Line::styled(format!("    ── {} ──", status.base), dim()),
    }
}

fn draw_git(f: &mut Frame, app: &App, content: Rect) {
    let Some(view) = &app.git else {
        return;
    };
    let Some(status) = app.git_status.get(&view.id) else {
        f.render_widget(Paragraph::new(Line::styled("loading…", dim())), content);
        return;
    };
    let rows = app.git_rows();
    let width = content.width as usize;
    let max_list = (content.height / 2)
        .max(8)
        .min(content.height.saturating_sub(2));
    let list_h = (rows.len() as u16).min(max_list);
    let fixed = rows
        .iter()
        .take_while(|r| matches!(r, GitRow::Head | GitRow::Base | GitRow::Blank))
        .count()
        .min(list_h as usize);
    let room = list_h as usize - fixed;
    let offset = (view.cursor.saturating_sub(fixed) + 1).saturating_sub(room);
    let line = |i: usize, row: &GitRow| {
        let line = git_row(app, status, row);
        if i == view.cursor {
            cursor_line(line)
        } else {
            line
        }
    };
    let lines: Vec<Line> = rows[..fixed]
        .iter()
        .enumerate()
        .map(|(i, r)| line(i, r))
        .chain(
            rows.iter()
                .enumerate()
                .skip(fixed + offset)
                .take(room)
                .map(|(i, r)| line(i, r)),
        )
        .collect();
    f.render_widget(
        Paragraph::new(lines),
        Rect::new(content.x, content.y, content.width, list_h),
    );
    if content.height <= list_h + 1 {
        return;
    }
    let rule_y = content.y + list_h;
    f.render_widget(
        Paragraph::new(Line::styled("─".repeat(width), dim())),
        Rect::new(content.x, rule_y, content.width, 1),
    );
    let detail = Rect::new(
        content.x,
        rule_y + 1,
        content.width,
        content.height - list_h - 1,
    );
    let text = match &app.git_detail {
        Some((_, raw)) => {
            let mut t = raw
                .as_str()
                .into_text()
                .unwrap_or_else(|_| Text::raw(raw.clone()));
            for line in &mut t.lines {
                let plain: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
                if plain.trim_end() == "---" {
                    *line = Line::styled("─".repeat(width), dim());
                }
            }
            t
        }
        None if rows.get(view.cursor).and_then(git_view::item).is_some() => {
            Text::styled("loading…", dim())
        }
        None => Text::default(),
    };
    f.render_widget(Paragraph::new(text).scroll((view.scroll, 0)), detail);
}

fn todo_row(app: &App, row: &TodoRow, width: usize) -> Line<'static> {
    let folded = |stage| {
        app.todo_view
            .as_ref()
            .is_some_and(|v| v.folded.contains(&stage))
    };
    match row {
        TodoRow::Heading(stage, n) => {
            let chevron = if folded(*stage) { '▸' } else { '▾' };
            Line::styled(format!("{chevron} {} ({n})", stage.word()), title())
        }
        TodoRow::Item(id) => {
            let Some(t) = app.todo(*id) else {
                return Line::default();
            };
            let (mark, mark_style) = match t.stage {
                Stage::Open => (TODO_MARK.to_string(), Style::new()),
                Stage::Done => ("✓".to_string(), dim()),
                Stage::Started => match t.session.and_then(|id| app.state.session(id)) {
                    Some(s) => session_glyph(app, s),
                    None => ("·".to_string(), dim()),
                },
            };
            let right = match t.stage {
                Stage::Started => t
                    .session
                    .and_then(|id| app.state.session(id))
                    .map(|s| format!("→ {}", s.name))
                    .unwrap_or_else(|| "→ gone".into()),
                Stage::Done => ago(now() - t.done_at.unwrap_or(t.created_at)),
                Stage::Open => ago(now() - t.created_at),
            };
            let right = truncate(&right, width / 3);
            let room = width.saturating_sub(4 + 1 + UnicodeWidthStr::width(right.as_str()));
            let text_style = if t.stage == Stage::Done {
                dim()
            } else {
                Style::new()
            };
            Line::from(vec![
                Span::raw("  "),
                Span::styled(mark, mark_style),
                Span::raw(" "),
                Span::styled(pad(t.title(), room), text_style),
                Span::raw(" "),
                Span::styled(right, dim()),
            ])
        }
    }
}

fn todo_detail(app: &App, t: &crate::todo::Todo, width: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line> = wrap(t.title(), width)
        .into_iter()
        .map(|l| Line::styled(l, heading()))
        .collect();
    let body = t.body();
    if !body.is_empty() {
        lines.push(Line::default());
        for para in body.lines() {
            if para.trim().is_empty() {
                lines.push(Line::default());
                continue;
            }
            let indent: String = para.chars().take_while(|c| c.is_whitespace()).collect();
            let inner = width.saturating_sub(indent.len()).max(1);
            for l in wrap(para, inner) {
                lines.push(Line::raw(format!("{indent}{l}")));
            }
        }
    }
    lines.push(Line::default());
    let mut captured = vec![Span::raw(ago(now() - t.created_at))];
    if let Some(from) = &t.from {
        captured.push(Span::styled(" from ", dim()));
        captured.push(Span::raw(from.clone()));
    }
    lines.push(fact("captured", captured));
    if let Some(s) = t.session.and_then(|id| app.state.session(id)) {
        lines.push(fact("session", vec![Span::raw(s.name.clone())]));
    }
    if let Some(at) = t.done_at {
        lines.push(fact("done", vec![Span::raw(ago(now() - at))]));
    }
    lines
}

fn draw_todos(f: &mut Frame, app: &App, content: Rect) {
    let Some(view) = &app.todo_view else {
        return;
    };
    let rows = app.todo_rows();
    if rows.is_empty() {
        let lines = vec![
            Line::styled("no todos yet", dim()),
            Line::default(),
            Line::from(vec![
                Span::styled("alt-n", key()),
                Span::raw(" capture one, here or inside any session"),
            ]),
        ];
        f.render_widget(Paragraph::new(lines), content);
        return;
    }
    let width = content.width as usize;
    let max_list = (content.height / 2)
        .max(6)
        .min(content.height.saturating_sub(2));
    let list_h = (rows.len() as u16).min(max_list);
    let offset = (view.cursor + 1).saturating_sub(list_h as usize);
    let lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(offset)
        .take(list_h as usize)
        .map(|(i, r)| {
            let line = todo_row(app, r, width);
            if i == view.cursor {
                cursor_line(line)
            } else {
                line
            }
        })
        .collect();
    f.render_widget(
        Paragraph::new(lines),
        Rect::new(content.x, content.y, content.width, list_h),
    );
    if content.height <= list_h + 1 {
        return;
    }
    let rule_y = content.y + list_h;
    f.render_widget(
        Paragraph::new(Line::styled("─".repeat(width), dim())),
        Rect::new(content.x, rule_y, content.width, 1),
    );
    let detail = Rect::new(
        content.x,
        rule_y + 1,
        content.width,
        content.height - list_h - 1,
    );
    let text = match app.selected_todo() {
        Some(t) => todo_detail(app, t, width),
        None => vec![Line::styled("tab folds this section", dim())],
    };
    f.render_widget(Paragraph::new(text).scroll((view.scroll, 0)), detail);
}
