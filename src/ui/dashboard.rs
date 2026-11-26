use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{
    WAITING, bold, branch, context_style, cursor_line, dim, model, name, pad, panel, pr, repo,
    session_glyph, titled,
};
use crate::app::App;
use crate::cost;
use crate::format::{ago, now};
use crate::lifecycle::worktree_missing;
use crate::rows::{self, Glyph, Row};
use crate::state::Session;
use crate::status::last_line;

#[derive(Clone, Copy, PartialEq)]
enum Col {
    Name,
    Repo,
    Branch,
    Diff,
    Pr,
    Model,
    Ctx,
    Cost,
    Age,
    Active,
}

const COLUMNS: [(Col, &str, usize, bool); 10] = [
    (Col::Name, "NAME", 20, false),
    (Col::Repo, "REPO", 14, false),
    (Col::Branch, "BRANCH", 20, true),
    (Col::Diff, "DIFF", 11, true),
    (Col::Pr, "PR", 7, true),
    (Col::Model, "MODEL", 12, true),
    (Col::Ctx, "CTX", 6, true),
    (Col::Cost, "COST", 8, true),
    (Col::Age, "AGE", 5, false),
    (Col::Active, "ACTIVE", 8, false),
];
const PREFIX: usize = 4;

struct Cells {
    text: HashMap<usize, String>,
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
    let mut title = titled("sessions", Some(&rows.len().to_string()));
    title
        .spans
        .push(Span::styled(format!("· sort {} ", app.sort.label()), dim()));
    let block = panel(title);
    let inner = block.inner(body);
    f.render_widget(block, body);
    let width = inner.width as usize;

    let sessions: Vec<&Session> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Session(id) => app.state.session(*id),
            _ => None,
        })
        .collect();
    let cells: Vec<Cells> = sessions.iter().map(|s| cells(app, labels, s)).collect();
    let shown: Vec<usize> = COLUMNS
        .iter()
        .enumerate()
        .filter(|(i, (_, _, _, optional))| !optional || cells.iter().any(|c| !c.text[i].is_empty()))
        .map(|(i, _)| i)
        .collect();

    let mut lines = vec![
        totals(app),
        Line::styled("─".repeat(width), dim()),
        header(&shown),
    ];
    let fixed: usize = PREFIX + shown.iter().map(|i| COLUMNS[*i].2).sum::<usize>();
    let last_w = width.saturating_sub(fixed);
    let room = (inner.height as usize).saturating_sub(lines.len());
    let selected = app.selected_index();
    let offset = selected.map_or(0, |i| (i + 1).saturating_sub(room));
    for (i, (s, c)) in sessions
        .iter()
        .zip(&cells)
        .enumerate()
        .skip(offset)
        .take(room)
    {
        let line = session_line(app, s, c, &shown, last_w);
        if Some(i) == selected && !app.tabs_focused {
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

fn header(shown: &[usize]) -> Line<'static> {
    let mut text = " ".repeat(PREFIX);
    for i in shown {
        let (_, label, w, _) = COLUMNS[*i];
        text.push_str(&pad(label, w));
    }
    text.push_str("LAST");
    Line::styled(text, bold())
}

fn cells(app: &App, labels: &HashMap<PathBuf, String>, s: &Session) -> Cells {
    let t = now();
    let status = app.statuses.get(&s.id);
    let usage = app.usage.get(&s.id);
    let glyph = rows::glyph(s, status);
    let (active, active_style) = if worktree_missing(s) {
        ("gone".to_string(), Style::new().fg(WAITING))
    } else {
        (ago(t - rows::active_at(s, &app.statuses)), Style::new())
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
    let text = COLUMNS
        .iter()
        .enumerate()
        .map(|(i, (col, ..))| {
            let v = match col {
                Col::Name => s.name.clone(),
                Col::Repo => rows::group_label(&s.group, labels),
                Col::Branch => s.branch.clone().unwrap_or_default(),
                Col::Diff => app
                    .stats
                    .get(&s.id)
                    .filter(|&&(a, d)| (a, d) != (0, 0))
                    .map(|(a, d)| format!("+{a} −{d}"))
                    .unwrap_or_default(),
                Col::Pr => app.prs.get(&s.id).cloned().unwrap_or_default(),
                Col::Model => usage.and_then(|u| u.model.clone()).unwrap_or_default(),
                Col::Ctx => usage
                    .and_then(|u| u.context_pct)
                    .map(|p| format!("{p}%"))
                    .unwrap_or_default(),
                Col::Cost => app
                    .costs
                    .get(&s.id)
                    .map(|c| cost::format(*c))
                    .unwrap_or_default(),
                Col::Age => ago(t - s.created_at),
                Col::Active => active.clone(),
            };
            (i, v)
        })
        .collect();
    Cells {
        text,
        active_style,
        ctx_style: usage
            .and_then(|u| u.context_pct)
            .map_or(Style::new(), context_style),
        last,
        last_style,
    }
}

fn session_line(
    app: &App,
    s: &Session,
    c: &Cells,
    shown: &[usize],
    last_w: usize,
) -> Line<'static> {
    let (glyph, gstyle) = session_glyph(app, s);
    let mut spans = vec![Span::raw(" "), Span::styled(glyph, gstyle), Span::raw("  ")];
    for i in shown {
        let (col, _, w, _) = COLUMNS[*i];
        let text = pad(&c.text[i], w.saturating_sub(2)) + "  ";
        let style = match col {
            Col::Name => name(),
            Col::Repo => repo(),
            Col::Pr => pr(),
            Col::Active => c.active_style,
            Col::Model => model(),
            Col::Ctx => c.ctx_style,
            Col::Diff => Style::new(),
            Col::Cost => dim(),
            Col::Branch => branch(),
            Col::Age => Style::new(),
        };
        spans.push(Span::styled(text, style));
    }
    spans.push(Span::styled(
        pad(&c.last, last_w).trim_end().to_string(),
        c.last_style,
    ));
    Line::from(spans)
}
