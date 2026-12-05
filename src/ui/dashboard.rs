use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{
    WAITING, bold, branch, context_style, cursor_line, dim, in_place, model, name, pad, pad_left,
    panel, pr, repo, session_glyph,
};
use crate::app::App;
use crate::dash::{self, Col};
use crate::lifecycle::worktree_missing;
use crate::rows::{self, Glyph, Row};
use crate::state::Session;
use crate::status::last_line;

struct Cells {
    text: HashMap<Col, String>,
    active_style: Style,
    ctx_style: Style,
    last: String,
    last_style: Style,
}

pub fn draw(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>, body: Rect) {
    if body.height == 0 {
        return;
    }
    let rows = app.visible_rows();
    let block = panel(super::sessions_title(app, rows.len(), None));
    let inner = block.inner(body);
    f.render_widget(block, body);
    let width = inner.width as usize;

    let ids: Vec<_> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Session(id) => Some(*id),
            _ => None,
        })
        .collect();
    let sessions: Vec<&Session> = ids.iter().filter_map(|id| app.state.session(*id)).collect();
    let shown: Vec<Col> = dash::visible(app, labels, &ids)
        .into_iter()
        .filter(|c| *c != Col::Status)
        .collect();
    let cells: Vec<Cells> = sessions
        .iter()
        .map(|s| cells(app, labels, s, &shown))
        .collect();

    let mut lines = vec![
        totals(app),
        Line::styled("─".repeat(width), dim()),
        header(app, &shown, true),
    ];
    let fixed: usize = Col::Status.width() + shown.iter().map(|c| c.width()).sum::<usize>();
    let last_w = width.saturating_sub(fixed);
    let room = (inner.height as usize).saturating_sub(lines.len());
    let selected = app.selected_index();
    let offset = selected.map_or(0, |i| (i + 1).saturating_sub(room));
    let on_rows = !app.tabs_focused && !app.subtabs_focused && app.header.is_none();
    for (i, (s, c)) in sessions
        .iter()
        .zip(&cells)
        .enumerate()
        .skip(offset)
        .take(room)
    {
        let line = session_line(app, s, c, &shown, last_w);
        if Some(i) == selected && on_rows {
            lines.push(cursor_line(line));
        } else {
            lines.push(line);
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn totals(app: &App) -> Line<'static> {
    let (add, del) = app
        .stats
        .values()
        .fold((0, 0), |(a, d), (x, y)| (a + x, d + y));
    let prs = app.prs.len();
    Line::from(vec![
        Span::raw(" "),
        Span::styled(format!("+{add}"), Style::new().fg(Color::Green)),
        Span::raw(" "),
        Span::styled(format!("−{del}"), Style::new().fg(Color::Red)),
        Span::styled(
            format!("   {prs} {}", if prs == 1 { "PR" } else { "PRs" }),
            pr(),
        ),
    ])
}

fn header_cell(app: &App, col: Col) -> Span<'static> {
    let sort = app.current_sort();
    let sorted = sort.col == col;
    let mut text = col.label().to_string();
    if sorted {
        text.push(' ');
        text.push_str(sort.chevron());
    }
    let style = if app.header == Some(col) {
        super::title().add_modifier(Modifier::UNDERLINED)
    } else if sorted {
        super::title()
    } else {
        bold()
    };
    Span::styled(text, style)
}

pub(super) fn header(app: &App, shown: &[Col], live: bool) -> Line<'static> {
    let marker = if app.header.is_some() {
        Span::styled("▌", Style::new().fg(Color::Cyan))
    } else {
        Span::raw(" ")
    };
    let mut spans = vec![marker];
    if live {
        spans.push(header_cell(app, Col::Status));
        let used: usize = spans.iter().map(|s| s.width()).sum();
        spans.push(Span::raw(
            " ".repeat(Col::Status.width().saturating_sub(used)),
        ));
    }
    for col in shown {
        let cell = header_cell(app, *col);
        let gap = col.width().saturating_sub(cell.width());
        let lead = if col.right_aligned() {
            gap.saturating_sub(2)
        } else {
            0
        };
        spans.push(Span::raw(" ".repeat(lead)));
        spans.push(cell);
        spans.push(Span::raw(" ".repeat(gap - lead)));
    }
    if live {
        spans.push(Span::styled("LAST", bold()));
    }
    Line::from(spans)
}

fn cells(app: &App, labels: &HashMap<PathBuf, String>, s: &Session, shown: &[Col]) -> Cells {
    let status = app.statuses.get(&s.id);
    let glyph = rows::glyph(s, status);
    let active_style = if worktree_missing(s) {
        Style::new().fg(WAITING)
    } else {
        Style::new()
    };
    let mut last = if app.creating.contains(&s.id) {
        "starting".to_string()
    } else {
        last_line(s.paused, status)
    };
    let last_style = if last.is_empty() {
        last = match glyph {
            Glyph::Running => "running",
            Glyph::Waiting => "waiting",
            Glyph::Idle => "idle",
            Glyph::Paused => "paused",
        }
        .to_string();
        dim()
    } else if glyph == Glyph::Waiting {
        Style::new().fg(WAITING)
    } else {
        Style::new()
    };
    Cells {
        text: shown
            .iter()
            .map(|c| (*c, dash::text(app, labels, s, *c)))
            .collect(),
        active_style,
        ctx_style: app
            .usage
            .get(&s.id)
            .and_then(|u| u.context_pct)
            .map_or(Style::new(), context_style),
        last,
        last_style,
    }
}

fn session_line(app: &App, s: &Session, c: &Cells, shown: &[Col], last_w: usize) -> Line<'static> {
    let (glyph, gstyle) = session_glyph(app, s);
    let gap = " ".repeat(Col::Status.width().saturating_sub(2));
    let mut spans = vec![Span::raw(" "), Span::styled(glyph, gstyle), Span::raw(gap)];
    for col in shown {
        let w = col.width().saturating_sub(2);
        let text = if col.right_aligned() {
            pad_left(&c.text[col], w)
        } else {
            pad(&c.text[col], w)
        } + "  ";
        let style = match col {
            Col::Status => Style::new(),
            Col::Name => name(),
            Col::Repo => repo(),
            Col::Pr => pr(),
            Col::Active => c.active_style,
            Col::Model => model(),
            Col::Ctx => c.ctx_style,
            Col::Diff => Style::new(),
            Col::Cost => dim(),
            Col::Branch if s.in_place() => in_place(),
            Col::Branch => branch(),
            Col::Age | Col::Lived | Col::Killed => Style::new(),
        };
        spans.push(Span::styled(text, style));
    }
    spans.push(Span::styled(
        pad(&c.last, last_w).trim_end().to_string(),
        c.last_style,
    ));
    Line::from(spans)
}
