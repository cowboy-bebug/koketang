use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::{DefaultTerminal, Frame};

use crate::format::now;
use crate::input::LineInput;
use crate::paths::Paths;
use crate::rows;
use crate::state::{Group, State};
use crate::todo::{self, Op, Todo};
use crate::ui;

#[derive(Debug, Clone, PartialEq)]
pub struct Origin {
    pub group: Group,
    pub from: Option<String>,
}

pub fn origin(state: &State, tmux_session: Option<&str>, cwd: &Path) -> Origin {
    if let Some(s) = tmux_session.and_then(|n| state.sessions.iter().find(|s| s.tmux_name() == n)) {
        return Origin {
            group: s.group.clone(),
            from: Some(s.name.clone()),
        };
    }
    let project = state
        .projects
        .iter()
        .filter(|p| cwd.starts_with(&p.path))
        .max_by_key(|p| p.path.components().count());
    Origin {
        group: project.map_or(Group::Global, |p| Group::Project(p.path.clone())),
        from: None,
    }
}

fn tmux(socket: Option<&str>) -> Command {
    let mut c = Command::new("tmux");
    if let Some(s) = socket {
        c.env_remove("TMUX").args(["-L", s]);
    }
    c
}

// tmux expands no formats in a popup's command and sets no TMUX_PANE there,
// but TMUX ends in the id of the session the popup was opened from.
fn target() -> Option<String> {
    std::env::var("TMUX_PANE").ok().or_else(|| {
        let tmux = std::env::var("TMUX").ok()?;
        session_target(&tmux)
    })
}

fn session_target(tmux: &str) -> Option<String> {
    let id = tmux.rsplit(',').next()?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| format!("${id}"))
}

fn tmux_session(socket: Option<&str>, target: &str) -> Option<String> {
    let out = tmux(socket)
        .args(["display-message", "-p", "-t", target, "#{session_name}"])
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !name.is_empty()).then_some(name)
}

fn announce(socket: Option<&str>, target: &str, session: Option<&str>, open: usize, label: &str) {
    if let Some(name) = session {
        let _ = tmux(socket)
            .args(["set-option", "-t", &format!("={name}:"), "@kkt_todos"])
            .arg(open.to_string())
            .output();
    }
    let _ = tmux(socket)
        .args(["display-message", "-d", "2000", "-t", target])
        .arg(format!("todo saved to {label}"))
        .output();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Draft {
    Save,
    Cancel,
    Editor,
    Typing,
}

pub fn draft_key(input: &mut LineInput, key: KeyEvent) -> Draft {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Enter if alt => input.insert('\n'),
        KeyCode::Char('j') if ctrl => input.insert('\n'),
        KeyCode::Enter if input.text.trim().is_empty() => {}
        KeyCode::Enter => return Draft::Save,
        KeyCode::Esc => return Draft::Cancel,
        KeyCode::Char('c') if ctrl => return Draft::Cancel,
        KeyCode::Char('g') if ctrl => return Draft::Editor,
        _ => {
            input.handle(key);
        }
    }
    Draft::Typing
}

struct Pane {
    area: Rect,
    lines: Vec<String>,
}

// The popup covers the whole window, so it repaints what it hides and fades
// it like the TUI does behind its own dialogs.
struct Scene {
    title: String,
    panes: Vec<Pane>,
    palette: Option<ui::Palette>,
}

fn panes(socket: Option<&str>, target: &str) -> Vec<Pane> {
    let Ok(out) = tmux(socket)
        .args(["list-panes", "-t", target, "-F"])
        .arg("#{pane_left} #{pane_top} #{pane_width} #{pane_height} #{pane_id}")
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let n = |i: usize| f.get(i)?.parse::<u16>().ok();
            let area = Rect::new(n(0)?, n(1)?, n(2)?, n(3)?);
            let out = tmux(socket)
                .args(["capture-pane", "-p", "-M", "-t", f.get(4)?])
                .output()
                .ok()?;
            let lines = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(String::from)
                .collect();
            Some(Pane { area, lines })
        })
        .collect()
}

fn palette(socket: Option<&str>) -> Option<ui::Palette> {
    let out = tmux(socket)
        .args(["show-options", "-gqv", "@kkt_palette"])
        .output()
        .ok()?;
    let p = ui::Palette::decode(&String::from_utf8_lossy(&out.stdout))?;
    ui::set_tones(p.bg, p.fg);
    Some(p)
}

fn draw(f: &mut Frame, input: &LineInput, scene: &Scene) {
    let size = f.area();
    for p in &scene.panes {
        let area = p.area.intersection(size);
        for (y, line) in (area.y..area.bottom()).zip(&p.lines) {
            f.buffer_mut().set_stringn(
                area.x,
                y,
                line,
                area.width as usize,
                ratatui::style::Style::new(),
            );
        }
    }
    ui::draft_dialog(f, &scene.title, input, scene.palette);
}

fn edit_externally(
    terminal: &mut DefaultTerminal,
    dir: &Path,
    input: &mut LineInput,
) -> Result<()> {
    let file = todo::draft_path(dir);
    std::fs::write(&file, &input.text)?;
    ratatui::restore();
    let status = todo::editor_command(&file).status();
    *terminal = ratatui::init();
    status?;
    *input = LineInput::new(todo::read_draft(&file)?);
    Ok(())
}

fn prompt(terminal: &mut DefaultTerminal, paths: &Paths, scene: &Scene) -> Result<Option<String>> {
    let mut input = LineInput::default();
    let dir = paths.todos_file.parent().unwrap_or(Path::new("."));
    loop {
        terminal.draw(|f| draw(f, &input, scene))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        match draft_key(&mut input, key) {
            Draft::Save => return Ok(Some(input.text)),
            Draft::Cancel => return Ok(None),
            Draft::Editor => edit_externally(terminal, dir, &mut input)?,
            Draft::Typing => {}
        }
    }
}

pub fn run(state_dir: Option<PathBuf>, socket: Option<String>) -> Result<()> {
    let mut paths = Paths::from_env()?;
    if let Some(dir) = state_dir {
        paths.state_file = dir.join("state.json");
        paths.todos_file = dir.join("todos.json");
    }
    let socket = socket.as_deref().filter(|s| !s.is_empty());
    let state = State::load(&paths.state_file)?;
    let cwd = std::env::current_dir().unwrap_or_default();
    let target = target();
    let session = target.as_deref().and_then(|t| tmux_session(socket, t));
    let origin = origin(&state, session.as_deref(), &cwd);
    let label = rows::group_label(&origin.group, &rows::project_labels(&state.projects));
    let scene = Scene {
        title: "new todo".into(),
        panes: target
            .as_deref()
            .map_or_else(Vec::new, |t| panes(socket, t)),
        palette: palette(socket),
    };
    let mut terminal = ratatui::init();
    let text = prompt(&mut terminal, &paths, &scene);
    ratatui::restore();
    if let Some(text) = text? {
        let group = origin.group.clone();
        let t = Todo::new(&text, origin.group, origin.from, now());
        let todos = todo::update(&paths.todos_file, &Op::Add(t))?;
        let open = todos
            .iter()
            .filter(|t| t.group == group && t.stage == todo::Stage::Open)
            .count();
        if let Some(target) = &target {
            announce(socket, target, session.as_deref(), open, &label);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Project, Session};
    use std::path::PathBuf;

    fn state() -> State {
        State {
            groups: vec![],
            projects: vec![Project::new("/r/app"), Project::new("/r/app/sub")],
            sessions: vec![Session {
                id: uuid::Uuid::new_v4(),
                name: "fix poller".into(),
                group: Group::Project(PathBuf::from("/r/app")),
                branch: None,
                base: None,
                worktree: None,
                created_at: 0,
                paused: false,
            }],
        }
    }

    #[test]
    fn session_target_is_the_last_field_of_tmux() {
        assert_eq!(
            session_target("/tmp/tmux-502/koketang,78818,169").as_deref(),
            Some("$169")
        );
        assert_eq!(session_target("/tmp/tmux-502/koketang,78818,"), None);
        assert_eq!(session_target(""), None);
    }

    #[test]
    fn origin_prefers_the_session_then_the_deepest_project_holding_cwd() {
        let st = state();
        let name = st.sessions[0].tmux_name();
        assert_eq!(
            origin(&st, Some(&name), Path::new("/elsewhere")),
            Origin {
                group: Group::Project("/r/app".into()),
                from: Some("fix poller".into()),
            }
        );
        assert_eq!(
            origin(&st, Some("kkt-gone"), Path::new("/r/app/sub/src")).group,
            Group::Project("/r/app/sub".into())
        );
        assert_eq!(origin(&st, None, Path::new("/tmp")).group, Group::Global);
    }

    #[test]
    fn popup_fades_the_window_behind_a_dialog_with_its_own_cursor() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::style::Modifier;
        let palette = ui::Palette::new((250, 250, 250), (30, 30, 30));
        let scene = Scene {
            title: "new todo".into(),
            panes: vec![Pane {
                area: Rect::new(0, 0, 80, 24),
                lines: vec!["claude was here".into()],
            }],
            palette: Some(palette),
        };
        let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let input = LineInput::new("ab\ncd");
        t.draw(|f| draw(f, &input, &scene)).unwrap();
        let buf = t.backend().buffer();
        let row = |y| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert!(row(0).starts_with("claude was here"));
        assert_eq!(buf[(0, 0)].fg, palette.backdrop);
        let top = (0..24).find(|&y| row(y).contains("new todo"));
        let top = top.expect("dialog title");
        let left = row(top).find('┌').unwrap() as u16;
        let reversed = |x, y| buf[(x, y)].modifier.contains(Modifier::REVERSED);
        assert!(reversed(left + 5, top + 3));
        assert!(!reversed(left + 4, top + 3));
        assert_eq!(buf[(left + 3, top + 2)].bg, palette.popup);
        t.draw(|f| draw(f, &LineInput::default(), &scene)).unwrap();
        let buf = t.backend().buffer();
        assert!(row_of(buf, top + 2).contains("what did you notice?"));
        assert!(
            buf[(left + 3, top + 2)]
                .modifier
                .contains(Modifier::REVERSED)
        );
    }

    fn row_of(buf: &ratatui::buffer::Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
    }

    #[test]
    fn draft_keys() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let mut i = LineInput::default();
        assert_eq!(draft_key(&mut i, key(KeyCode::Enter)), Draft::Typing);
        draft_key(&mut i, key(KeyCode::Char('a')));
        draft_key(
            &mut i,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        );
        draft_key(&mut i, KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        assert_eq!(i.text, "a\n\n");
        assert_eq!(draft_key(&mut i, key(KeyCode::Enter)), Draft::Save);
        assert_eq!(
            draft_key(
                &mut i,
                KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL)
            ),
            Draft::Editor
        );
        assert_eq!(draft_key(&mut i, key(KeyCode::Esc)), Draft::Cancel);
    }
}
