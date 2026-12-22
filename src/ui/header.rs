use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{dim, glyph_style, label, limit_style, logo, panel};
use crate::app::{App, INTRO_FRAMES};
use crate::cost;
use crate::format::{clock, day_clock};
use crate::rows::{self, Glyph};

pub const HEIGHT: u16 = 6;

const LOGO: [&str; 4] = [
    r" _           _           _                        ",
    r"| |__  ___  | |__  ___  | |_   __ _   _ _    __ _ ",
    r"| / / / _ \ | / / / -_) |  _| / _` | | ' \  / _` |",
    r"|_\_\ \___/ |_\_\ \___|  \__| \__,_| |_||_| \__, |",
];

const TAILS: &str = r"                                            |___/ ";

const CRAB: [&str; 4] = [
    ".RR............RR.",
    "R..R..........R..R",
    ".RR...RRRRRR...RR.",
    "...R.RRKRRKRR.R...",
];
const SNAP: &str = ".RR............RR.";
const POT: [&str; 4] = [
    "LLLLLLLLLLLLLLLLLL",
    ".PPPPPPPPPPPPPPPP.",
    "..PPPPPPPPPPPPPP..",
    "...PPPPPPPPPPPP...",
];
const ICON_W: u16 = POT[0].len() as u16;
const RISE: [usize; INTRO_FRAMES as usize] = [4, 4, 3, 3, 2, 2, 1, 0, 0, 0];
const BUBBLE_COLS: [usize; 2] = [4, 13];

// The mascot keeps its own colours so it looks the same on every theme; only
// the pot shifts so it stays visible on dark backgrounds.
pub(super) const CRAB_RED: Color = Color::Rgb(0xd6, 0x5a, 0x4f);
const EYES: Color = Color::Rgb(0x1a, 0x1a, 0x1a);

/// The pot's (rim, body) colours.
pub(super) fn pot(light: Option<bool>) -> (Color, Color) {
    match light {
        Some(true) => (Color::Rgb(0x5c, 0x5c, 0x5c), Color::Rgb(0x3d, 0x3d, 0x3d)),
        Some(false) => (Color::Rgb(0x8a, 0x8a, 0x8a), Color::Rgb(0x4c, 0x4c, 0x4c)),
        None => (Color::DarkGray, Color::DarkGray),
    }
}

fn pixel(c: u8) -> Option<Color> {
    match c {
        b'R' => Some(CRAB_RED),
        b'K' => Some(EYES),
        b'L' => Some(pot(super::light_background()).0),
        b'P' => Some(pot(super::light_background()).1),
        b'O' => Some(Color::Reset),
        _ => None,
    }
}

fn busy(app: &App, g: Glyph) -> bool {
    app.state
        .sessions
        .iter()
        .any(|s| rows::glyph(s, app.statuses.get(&s.id)) == g)
}

fn frame(app: &App) -> Vec<Vec<u8>> {
    let mut grid: Vec<Vec<u8>> = vec![vec![b'.'; ICON_W as usize]; 4];
    grid.extend(POT.iter().map(|r| r.as_bytes().to_vec()));
    let f = app.frame;
    let intro = app.animations && f < INTRO_FRAMES;
    let (rise, snap) = if intro {
        (RISE[f as usize], f == 7 || f == 9)
    } else {
        let snap = app.animations && busy(app, Glyph::Waiting) && (f / 4).is_multiple_of(2);
        (0, snap)
    };
    for (r, row) in CRAB.iter().enumerate() {
        let y = r + rise;
        if y < 4 {
            let row = if snap && r == 1 { SNAP } else { row };
            grid[y] = row.as_bytes().to_vec();
        }
    }
    if app.animations && !intro && busy(app, Glyph::Running) {
        for (i, col) in BUBBLE_COLS.iter().enumerate() {
            let y = 3 - ((f / 2 + i as u64 * 2) % 4) as usize;
            grid[y][*col] = b'O';
        }
    }
    grid
}

fn icon(app: &App) -> Vec<Line<'static>> {
    frame(app)
        .chunks(2)
        .map(|pair| {
            let spans = pair[0]
                .iter()
                .zip(pair[1].iter())
                .map(|(&t, &b)| match (pixel(t), pixel(b)) {
                    (None, None) => Span::raw(" "),
                    (Some(t), None) => Span::styled("▀", Style::new().fg(t).bg(Color::Reset)),
                    (None, Some(b)) => Span::styled("▄", Style::new().fg(b).bg(Color::Reset)),
                    (Some(t), Some(b)) if t == b => Span::styled("█", Style::new().fg(t)),
                    (Some(t), Some(b)) => Span::styled("▀", Style::new().fg(t).bg(b)),
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}

const LABEL_W: usize = 10;

fn row(name: &str, mut value: Vec<Span<'static>>) -> Line<'static> {
    if value.is_empty() {
        return Line::default();
    }
    let mut spans = vec![Span::styled(format!("{name:<LABEL_W$}"), label())];
    spans.append(&mut value);
    Line::from(spans)
}

fn bar(pct: u8) -> String {
    let filled = (usize::from(pct) * 10).div_ceil(100).min(10);
    format!("[{}{}]", "▓".repeat(filled), "░".repeat(10 - filled))
}

fn info(app: &App) -> Vec<Line<'static>> {
    let n = app.state.sessions.len();
    let projects = app.state.projects.len();
    let mut sessions = vec![Span::raw(if n == 0 {
        "none".to_string()
    } else {
        format!(
            "{n} in {projects} {}",
            if projects == 1 { "project" } else { "projects" }
        )
    })];

    let mut counts = [0usize; 4];
    for s in &app.state.sessions {
        counts[rows::glyph(s, app.statuses.get(&s.id)) as usize] += 1;
    }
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
        sessions.push(Span::raw("   "));
        sessions.push(Span::styled(
            format!("{} {c} {word}", g.char()),
            glyph_style(g),
        ));
    }
    if let Some(f) = &app.filter
        && !app.filter_editing
    {
        sessions.push(Span::raw("   "));
        sessions.push(Span::styled("filter ", label()));
        sessions.push(Span::raw(format!("/{}", f.text)));
    }

    let mut spend = Vec::new();
    if !app.costs.is_empty() || app.spent > 0.0 {
        let live: f64 = app.costs.values().sum();
        spend.push(Span::raw(cost::format(live)));
        if app.spent > 0.0 {
            spend.push(Span::styled(" · ", dim()));
            spend.push(Span::raw(format!(
                "{} all time",
                cost::format(live + app.spent)
            )));
        }
    }

    let mut limits = Vec::new();
    let (five, week) = crate::usage::current(app.usage.values(), crate::format::now());
    let shown: Vec<_> = [
        ("5-hour", five, clock as fn(i64) -> String),
        ("weekly", week, day_clock),
    ]
    .into_iter()
    .filter_map(|(name, limit, when)| limit.map(|l| (name, l, when)))
    .collect();
    let pct_w = shown
        .iter()
        .map(|(_, l, _)| format!("{}%", l.used_pct).len())
        .max()
        .unwrap_or(0);
    for (name, l, when) in shown {
        let style = limit_style(l.used_pct);
        let pct = format!("{}%", l.used_pct);
        limits.push(vec![
            Span::raw(format!("{name}  ")),
            Span::styled(bar(l.used_pct), style),
            Span::styled(format!(" {pct:<pct_w$}"), style),
            Span::styled(format!(" (resets {})", when(l.resets_at)), dim()),
        ]);
    }
    let mut limits = limits.into_iter();
    vec![
        row("sessions", sessions),
        row("cost", spend),
        row("session", limits.next().unwrap_or_default()),
        row("", limits.next().unwrap_or_default()),
    ]
}

pub fn draw(f: &mut Frame, app: &App, area: Rect) {
    let title = Line::from(Span::styled(
        format!(" koketang {} ", env!("CARGO_PKG_VERSION")),
        logo(),
    ));
    let block = panel(title);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let info = info(app);
    let info_w = info.iter().map(Line::width).max().unwrap_or(0) as u16 + 2;
    let lines: Vec<Line> = LOGO.iter().map(|l| Line::styled(*l, logo())).collect();
    let logo_w = lines.iter().map(Line::width).max().unwrap_or(0) as u16;
    let mut right_w = 0;
    if inner.width >= logo_w + 1 + info_w {
        right_w = logo_w + 1;
        let right = Rect::new(inner.right() - right_w, inner.y, logo_w, inner.height);
        f.render_widget(Paragraph::new(lines), right);
        let y = area.bottom() - 1;
        for (x, c) in (right.x..).zip(TAILS.chars()) {
            if c != ' ' {
                f.buffer_mut()[(x, y)].set_char(c).set_style(logo());
            }
        }
        if inner.width >= right_w + ICON_W + 2 + info_w {
            right_w += ICON_W + 2;
            let x = right.x - ICON_W - 2;
            f.render_widget(
                Paragraph::new(icon(app)),
                Rect::new(x, inner.y, ICON_W, inner.height),
            );
        }
    }
    let left = Rect::new(
        inner.x + 1,
        inner.y,
        inner.width.saturating_sub(right_w + 1),
        inner.height,
    );
    f.render_widget(Paragraph::new(info), left);
}
