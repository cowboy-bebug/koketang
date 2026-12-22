mod dashboard;
mod header;
mod history;
mod home;
mod overlay;
pub use overlay::draft_dialog;
mod overview;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Screen, TABS, VIEWS, View};
use crate::format::{now, truncate};
use crate::rows::{self, Glyph};
use crate::state::Session;

pub const GUTTER: u16 = 1;

pub fn list_width(total: u16) -> u16 {
    (total * 3 / 10).clamp(36, 50)
}
pub const PREVIEW_MIN_WIDTH: u16 = 100;
pub const FLASH_SECS: i64 = 5;

pub const WAITING: Color = Color::Yellow;

static DIM: OnceLock<Color> = OnceLock::new();
static LIGHT: OnceLock<bool> = OnceLock::new();

pub fn dim() -> Style {
    Style::new().fg(*DIM.get().unwrap_or(&Color::DarkGray))
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn logo() -> Style {
    bold().fg(Color::Yellow)
}

pub fn heading() -> Style {
    bold().fg(Color::Reset)
}

pub fn title() -> Style {
    bold().fg(Color::Cyan)
}

pub fn label() -> Style {
    bold().fg(Color::Yellow)
}

pub fn branch() -> Style {
    Style::new().fg(Color::Cyan)
}

pub const IN_PLACE: &str = "⌂";
pub const IN_PLACE_NAME: &str = "project folder";

pub fn in_place() -> Style {
    Style::new().fg(Color::Magenta)
}

pub fn titled(name: &str, count: Option<&str>) -> Line<'static> {
    let mut spans = vec![Span::styled(format!(" {name} "), title())];
    if let Some(c) = count {
        spans.push(Span::styled(format!("[{c}] "), bold().fg(Color::Yellow)));
    }
    Line::from(spans)
}

pub fn limit_style(pct: u8) -> Style {
    let c = match pct {
        0..50 => Color::Green,
        50..80 => Color::Yellow,
        _ => Color::Red,
    };
    Style::new().fg(c)
}

const POPUP_TINT: f32 = 0.14;
const DIM_MIX: f32 = 0.6;
const BACKDROP_MIX: f32 = 0.35;
const SHADOW_ON_LIGHT: f32 = 0.4;
const SHADOW_ON_DARK: f32 = 0.5;

fn blend(bg: (u8, u8, u8), fg: (u8, u8, u8), t: f32) -> Color {
    let mix = |b: u8, f: u8| (f32::from(b) + (f32::from(f) - f32::from(b)) * t).round() as u8;
    Color::Rgb(mix(bg.0, fg.0), mix(bg.1, fg.1), mix(bg.2, fg.2))
}

pub fn popup_tint(bg: (u8, u8, u8), fg: (u8, u8, u8)) -> Color {
    blend(bg, fg, POPUP_TINT)
}

pub fn dim_tone(bg: (u8, u8, u8), fg: (u8, u8, u8)) -> Color {
    blend(bg, fg, DIM_MIX)
}

pub fn backdrop_tone(bg: (u8, u8, u8), fg: (u8, u8, u8)) -> Color {
    blend(bg, fg, BACKDROP_MIX)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: (u8, u8, u8),
    pub fg: (u8, u8, u8),
    pub popup: Color,
    pub shadow: Color,
    pub backdrop: Color,
}

impl Palette {
    pub fn new(bg: (u8, u8, u8), fg: (u8, u8, u8)) -> Palette {
        Palette {
            bg,
            fg,
            popup: popup_tint(bg, fg),
            shadow: shadow_tone(bg, fg),
            backdrop: backdrop_tone(bg, fg),
        }
    }
}

impl Palette {
    pub fn encode(&self) -> String {
        let hex = |(r, g, b): (u8, u8, u8)| format!("{r:02x}{g:02x}{b:02x}");
        format!("{} {}", hex(self.bg), hex(self.fg))
    }

    pub fn decode(s: &str) -> Option<Palette> {
        let rgb = |h: &str| {
            let n = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
            Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
        };
        let (bg, fg) = s.trim().split_once(' ')?;
        Some(Palette::new(rgb(bg)?, rgb(fg)?))
    }
}

fn is_light(bg: (u8, u8, u8)) -> bool {
    u16::from(bg.0) + u16::from(bg.1) + u16::from(bg.2) > 3 * 128
}

pub fn light_background() -> Option<bool> {
    LIGHT.get().copied()
}

pub fn shadow_tone(bg: (u8, u8, u8), fg: (u8, u8, u8)) -> Color {
    if is_light(bg) {
        blend(bg, fg, SHADOW_ON_LIGHT)
    } else {
        blend(bg, (0, 0, 0), SHADOW_ON_DARK)
    }
}

pub fn set_tones(bg: (u8, u8, u8), fg: (u8, u8, u8)) {
    let _ = DIM.set(dim_tone(bg, fg));
    let _ = LIGHT.set(is_light(bg));
}

pub fn pr() -> Style {
    Style::new().fg(Color::Blue)
}

pub fn name() -> Style {
    Style::new()
}

pub fn repo() -> Style {
    Style::new()
}

pub fn key() -> Style {
    bold().fg(Color::Blue)
}

pub fn waiting_style() -> Style {
    bold().fg(WAITING)
}

pub fn panel(title: Line<'static>) -> Block<'static> {
    Block::bordered().border_style(dim()).title(title)
}

pub fn model() -> Style {
    Style::new().fg(Color::Magenta)
}

pub fn context_style(pct: u8) -> Style {
    if pct >= 80 {
        waiting_style()
    } else {
        Style::new()
    }
}

pub fn cursor_line(line: Line<'static>) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = line
        .spans
        .into_iter()
        .map(|s| {
            let style = s.style.add_modifier(Modifier::BOLD);
            Span::styled(s.content, style)
        })
        .collect();
    if let Some(first) = spans.first_mut()
        && first.content.starts_with(' ')
    {
        let rest: String = first.content.chars().skip(1).collect();
        first.content = rest.into();
    }
    spans.insert(0, Span::styled("▌", Style::new().fg(Color::Cyan)));
    Line::from(spans)
}

pub fn highlight() -> Style {
    Style::new().fg(Color::Black).bg(Color::Cyan)
}

pub fn glyph_style(g: Glyph) -> Style {
    match g {
        Glyph::Running => Style::new().fg(Color::Green),
        Glyph::Waiting => bold().fg(Color::Green),
        Glyph::Idle => Style::new().fg(Color::Green),
        Glyph::Paused => Style::new().fg(Color::Green),
    }
}

pub fn pad(s: &str, width: usize) -> String {
    let t = truncate(s, width);
    let w = UnicodeWidthStr::width(t.as_str());
    format!("{t}{}", " ".repeat(width.saturating_sub(w)))
}

pub fn pad_left(s: &str, width: usize) -> String {
    let t = truncate(s, width);
    let w = UnicodeWidthStr::width(t.as_str());
    format!("{}{t}", " ".repeat(width.saturating_sub(w)))
}

const SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];

pub fn spinner(app: &App) -> &'static str {
    SPINNER[((app.frame / 2) % SPINNER.len() as u64) as usize]
}

pub fn session_glyph(app: &App, s: &Session) -> (String, Style) {
    if app.creating.contains(&s.id) {
        let c = if app.animations { spinner(app) } else { "…" };
        return (c.into(), glyph_style(Glyph::Running));
    }
    let g = rows::glyph(s, app.statuses.get(&s.id));
    let style = glyph_style(g);
    match g {
        Glyph::Running if app.animations => (spinner(app).into(), style),
        Glyph::Waiting if app.animations && (app.frame / 4) % 2 == 1 => {
            (g.char().to_string(), style.remove_modifier(Modifier::BOLD))
        }
        _ => (g.char().to_string(), style),
    }
}

pub fn diff_spans(stats: Option<&(u32, u32)>) -> Vec<Span<'static>> {
    match stats {
        Some((a, d)) if (*a, *d) != (0, 0) => vec![
            Span::styled(format!("+{a}"), Style::new().fg(Color::Green)),
            Span::raw(" "),
            Span::styled(format!("−{d}"), Style::new().fg(Color::Red)),
        ],
        _ => vec![],
    }
}

struct Areas {
    top: Rect,
    tabs: Rect,
    body: Rect,
    footer: Rect,
}

fn header_height(size: Rect) -> u16 {
    if size.height >= 20 && size.width >= 60 {
        header::HEIGHT
    } else {
        1
    }
}

fn areas(size: Rect) -> Areas {
    let row = |y: u16, h: u16| Rect::new(size.x, size.y + y, size.width, h).intersection(size);
    let top = header_height(size).min(size.height);
    let gap = u16::from(top == header::HEIGHT);
    let body_y = top + 1 + gap;
    Areas {
        top: row(0, top),
        tabs: row(top, 1.min(size.height.saturating_sub(top))),
        body: row(body_y, size.height.saturating_sub(body_y + 1)),
        footer: row(size.height.saturating_sub(1), 1.min(size.height)),
    }
}

pub fn preview_area(size: Rect) -> Option<Rect> {
    if size.width < PREVIEW_MIN_WIDTH {
        return None;
    }
    let body = areas(size).body;
    let r = Rect::new(
        body.x + list_width(size.width) + GUTTER + 2,
        body.y + 1,
        body.width
            .saturating_sub(list_width(size.width) + GUTTER + 4),
        body.height.saturating_sub(2),
    );
    (r.width > 0 && r.height > 0).then_some(r)
}

fn right_aligned(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: u16) -> Line<'static> {
    let lw: usize = left.iter().map(|s| s.width()).sum();
    let rw: usize = right.iter().map(|s| s.width()).sum();
    let gap = (width as usize).saturating_sub(lw + rw).max(1);
    let mut spans = left;
    spans.push(Span::raw(" ".repeat(gap)));
    spans.extend(right);
    Line::from(spans)
}

fn top_line(app: &App, width: u16) -> Line<'static> {
    let mut left = vec![Span::styled(" koketang", logo())];
    if let Some(f) = &app.filter
        && !app.filter_editing
    {
        left.push(Span::styled(format!("  /{}", f.text), dim()));
    }
    let waiting = rows::waiting_count(&app.state, &app.statuses);
    let right = if waiting > 0 {
        vec![Span::styled(
            format!("◎ {waiting} waiting "),
            waiting_style(),
        )]
    } else {
        vec![]
    };
    right_aligned(left, right, width)
}

pub struct Tab {
    pub key: Option<String>,
    pub label: String,
    pub active: bool,
}

impl Tab {
    pub fn new(label: &str, active: bool) -> Tab {
        Tab {
            key: None,
            label: label.to_string(),
            active,
        }
    }
}

pub fn tab_spans(tabs: &[Tab], focused: bool) -> Vec<Span<'static>> {
    let plain = Style::new().fg(Color::Reset);
    let mut out = Vec::new();
    for (i, t) in tabs.iter().enumerate() {
        if i > 0 {
            out.push(Span::raw(" "));
        }
        if t.active {
            let text = match &t.key {
                Some(k) => format!(" {k} {} ", t.label),
                None => format!(" {} ", t.label),
            };
            let style = if focused {
                highlight().add_modifier(Modifier::BOLD)
            } else {
                heading().add_modifier(Modifier::REVERSED)
            };
            out.push(Span::styled(text, style));
            continue;
        }
        out.push(Span::raw(" "));
        if let Some(k) = &t.key {
            out.push(Span::styled(k.clone(), key()));
            out.push(Span::raw(" "));
        }
        out.push(Span::styled(t.label.clone(), plain));
        out.push(Span::raw(" "));
    }
    out
}

pub fn subject(what: Span<'static>) -> Vec<Span<'static>> {
    vec![
        Span::raw(" "),
        Span::styled("─ ", dim()),
        what,
        Span::raw(" "),
    ]
}

pub fn count(n: usize) -> Span<'static> {
    Span::styled(format!("[{n}]"), bold().fg(Color::Yellow))
}

pub fn sessions_title(app: &App, n: usize, open: Option<&str>) -> Line<'static> {
    let mut tabs: Vec<Tab> = VIEWS
        .iter()
        .map(|(v, label)| Tab::new(label, *v == app.view && open.is_none()))
        .collect();
    if open.is_some() {
        tabs.push(Tab::new("conversation", true));
    }
    let mut spans = tab_spans(&tabs, app.subtabs_focused);
    match open {
        Some(name) => spans.extend(subject(Span::styled(name.to_string(), title()))),
        None => {
            spans.extend(subject(count(n)));
            let sort = app.current_sort();
            spans.push(Span::styled(
                format!("· sort {} {} ", sort.col.word(), sort.chevron()),
                dim(),
            ));
        }
    }
    Line::from(spans)
}

fn tab_strip(app: &App, width: u16) -> Line<'static> {
    let tabs: Vec<Tab> = TABS
        .iter()
        .enumerate()
        .map(|(i, (screen, label))| Tab {
            key: Some((i + 1).to_string()),
            label: label.to_string(),
            active: *screen == app.screen,
        })
        .collect();
    let mut left = vec![Span::raw(" ")];
    left.extend(tab_spans(&tabs, app.tabs_focused));
    let right = if app.tabs_focused {
        vec![
            Span::styled("h l", key()),
            Span::raw(" switch  ·  "),
            Span::styled("j", key()),
            Span::raw(" back "),
        ]
    } else {
        vec![]
    };
    right_aligned(left, right, width)
}

pub fn key_hints(pairs: &[(&str, &str)]) -> Line<'static> {
    let mut spans = vec![Span::raw("  ")];
    for (i, (k, d)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("  ·  ", dim()));
        }
        spans.push(Span::styled(k.to_string(), key()));
        spans.push(Span::raw(format!(" {d}")));
    }
    Line::from(spans)
}

pub const DRAFT_HINTS: [(&str, &str); 4] = [
    ("enter", "save"),
    ("ctrl-j", "newline"),
    ("ctrl-g", "editor"),
    ("esc", "cancel"),
];

pub fn draft_rows(
    input: &crate::input::LineInput,
    width: usize,
    max: usize,
) -> (Vec<Line<'static>>, (usize, usize)) {
    let (rows, (row, col)) = input.wrapped(width);
    let skip = (row + 1).saturating_sub(max);
    let lines = rows
        .into_iter()
        .skip(skip)
        .take(max)
        .map(Line::raw)
        .collect();
    (lines, (row - skip, col))
}

fn footer(f: &mut Frame, app: &App, area: Rect) {
    use crate::keys::{Action, label};
    let [new, rename, filter, help, kill] = [
        Action::New,
        Action::Rename,
        Action::Filter,
        Action::Help,
        Action::Kill,
    ]
    .map(label);
    let line = if app.filter_editing {
        Line::from(vec![
            Span::styled(format!("  {filter}"), key()),
            Span::raw(format!("{}   ", app.filter_text())),
            Span::styled("ctrl-j k", key()),
            Span::raw(" move  "),
            Span::styled("·", dim()),
            Span::raw("  "),
            Span::styled("enter", key()),
            Span::raw(" done  "),
            Span::styled("·", dim()),
            Span::raw("  "),
            Span::styled("esc", key()),
            Span::raw(" clear"),
        ])
    } else if let Some((msg, at)) = &app.message
        && now() - at < FLASH_SECS
    {
        Line::from(Span::styled(format!("  {msg}"), Style::new().fg(WAITING)))
    } else if app.subtabs_focused {
        key_hints(&[
            ("h l", "live or killed"),
            ("j", "down"),
            ("enter", "rows"),
            ("k", "tabs"),
        ])
    } else if app.header.is_some() && app.screen == Screen::Sessions {
        key_hints(&[
            ("h l", "column"),
            ("enter", "sort"),
            ("j", "rows"),
            ("k", "up"),
        ])
    } else if app.todo_view.is_some() {
        key_hints(&[
            ("enter", "start or attach"),
            ("e", "edit"),
            ("d", "done"),
            ("x", "delete"),
            ("alt-n", "add"),
            ("tab", "fold"),
            ("h", "back"),
        ])
    } else if app.git.is_some() {
        key_hints(&[
            ("j k", "move"),
            ("tab", "fold"),
            ("J K", "scroll"),
            ("enter", "open"),
            ("h", "back"),
        ])
    } else {
        match app.screen {
            Screen::Home if matches!(app.selection, Some(crate::app::Selection::Heading(_))) => {
                key_hints(&[
                    ("l", "todos"),
                    ("tab", "fold"),
                    (&new, "new session"),
                    (&filter, "filter"),
                    (&help, "help"),
                ])
            }
            Screen::Home => key_hints(&[
                ("enter", "attach"),
                (&new, "new"),
                (&rename, "rename"),
                (&filter, "filter"),
                (&help, "help"),
            ]),
            Screen::Dashboard => {
                key_hints(&[("enter", "attach the longest waiting"), (&help, "help")])
            }
            Screen::Sessions if app.view == View::Live => {
                key_hints(&[("enter", "attach"), (&filter, "filter"), (&help, "help")])
            }
            Screen::Sessions if app.convo.is_some() => key_hints(&[
                ("j k", "scroll"),
                ("J K", "jump 10"),
                ("gg G", "ends"),
                ("tab", "back"),
            ]),
            Screen::Sessions => key_hints(&[
                ("tab", "conversation"),
                (&kill, "delete"),
                (&filter, "filter"),
                (&help, "help"),
            ]),
        }
    };
    f.render_widget(Paragraph::new(line), area);
    if app.filter_editing
        && let Some(input) = &app.filter
        && app.dialog.is_none()
    {
        let before: String = input.text.chars().take(input.cursor).collect();
        let x = area.x + 3 + UnicodeWidthStr::width(before.as_str()) as u16;
        if x < area.right() {
            f.set_cursor_position((x, area.y));
        }
    }
}

pub fn draw(f: &mut Frame, app: &App, labels: &HashMap<PathBuf, String>) {
    let size = f.area();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let a = areas(size);
    if a.top.height == header::HEIGHT {
        header::draw(f, app, a.top);
    } else {
        f.render_widget(Paragraph::new(top_line(app, size.width)), a.top);
    }
    f.render_widget(Paragraph::new(tab_strip(app, size.width)), a.tabs);
    match app.screen {
        Screen::Home => home::draw(f, app, labels, a.body, preview_area(size)),
        Screen::Dashboard => overview::draw(f, app, labels, a.body),
        Screen::Sessions if app.view == View::Live => dashboard::draw(f, app, labels, a.body),
        Screen::Sessions => history::draw(f, app, labels, a.body),
    }
    footer(f, app, a.footer);
    overlay::draw(f, app, labels, size);
}

#[cfg(test)]
mod tests;
