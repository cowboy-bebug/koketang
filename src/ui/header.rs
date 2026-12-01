use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{dim, glyph_style, label, limit_style, logo, panel};
use crate::app::{App, INTRO_FRAMES};
use crate::cost;
use crate::format::{ago, now};
use crate::rows::{self, Glyph};

pub const HEIGHT: u16 = 6;

const LOGO: [&str; 4] = [
    r" _                   _                 _          ",
    r"| |__  __ _   _ _   (_)  _ _    __ _  | |__   ___ ",
    r"| / / / _` | | ' \  | | | ' \  / _` | | '_ \ / -_)",
    r"|_\_\ \__,_| |_||_| |_| |_||_| \__,_| |_.__/ \___|",
];

const CRAB: [&str; 4] = [
    ".RR............RR.",
    "R..R..........R..R",
    ".RR...RRRRRR...RR.",
    "...R.RRKRRKRR.R...",
];
const SNAP: &str = ".RR............RR.";
const POT: [&str; 4] = [
    "PPPPPPPPPPPPPPPPPP",
    ".PPPPPPPPPPPPPPPP.",
    "..PPPPPPPPPPPPPP..",
    "...PPPPPPPPPPPP...",
];
const ICON_W: u16 = POT[0].len() as u16;
const RISE: [usize; INTRO_FRAMES as usize] = [4, 4, 3, 3, 2, 2, 1, 0, 0, 0];
const BUBBLE_COLS: [usize; 2] = [4, 13];

fn pixel(c: u8) -> Option<Color> {
    match c {
        b'R' => Some(Color::Red),
        b'K' => Some(Color::Black),
        b'P' => Some(Color::DarkGray),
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
        let snap = app.animations && busy(app, Glyph::Waiting) && (f / 4) % 2 == 0;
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
            status.push(Span::raw("  "));
        }
        status.push(Span::styled(
            format!("{} {c} {word}", g.char()),
            glyph_style(g),
        ));
    }
    let mut spend = Vec::new();
    if !app.costs.is_empty() || app.spent > 0.0 {
        let live: f64 = app.costs.values().sum();
        spend.push(Span::styled("cost ", label()));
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
    let latest = app
        .usage
        .values()
        .filter(|u| u.five_hour.is_some() || u.seven_day.is_some())
        .max_by_key(|u| u.at);
    if let Some(u) = latest {
        let now = now();
        for (name, limit) in [("5h", &u.five_hour), ("7d", &u.seven_day)] {
            let Some(l) = limit else { continue };
            if !limits.is_empty() {
                limits.push(Span::raw("   "));
            }
            limits.push(Span::styled(format!("{name} "), label()));
            limits.push(Span::styled(
                format!("{}%", l.used_pct),
                limit_style(l.used_pct),
            ));
            if name == "5h" {
                limits.push(Span::styled(
                    format!(" (resets in {})", ago(l.resets_at - now)),
                    dim(),
                ));
            }
        }
    }
    let mut top = vec![Span::raw(summary)];
    if let Some(f) = &app.filter
        && !app.filter_editing
    {
        top.push(Span::raw("   "));
        top.push(Span::styled("filter ", label()));
        top.push(Span::raw(format!("/{}", f.text)));
    }
    vec![
        Line::from(top),
        Line::from(status),
        Line::from(spend),
        Line::from(limits),
    ]
}

pub fn draw(f: &mut Frame, app: &App, area: Rect) {
    let title = Line::from(Span::styled(
        format!(" kaninabe {} ", env!("CARGO_PKG_VERSION")),
        logo(),
    ));
    let block = panel(title);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let info = info(app);
    let info_w = info.iter().map(Line::width).max().unwrap_or(0) as u16 + 2;
    let logo_w = LOGO[0].len() as u16;
    let mut right_w = 0;
    if inner.width >= logo_w + 1 + info_w {
        right_w = logo_w + 1;
        let right = Rect::new(inner.right() - right_w, inner.y, logo_w, inner.height);
        let lines: Vec<Line> = LOGO.iter().map(|l| Line::styled(*l, logo())).collect();
        f.render_widget(Paragraph::new(lines), right);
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
