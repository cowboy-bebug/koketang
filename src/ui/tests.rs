use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use uuid::Uuid;

use super::*;
use crate::app::INTRO_FRAMES;
use crate::app::{Dialog, Screen, View};
use crate::input::LineInput;
use crate::lifecycle::KillPlan;
use crate::state::{Group, Project, Session, State};
use crate::status::{Activity, Status};

fn sess(name: &str, group: Group, branch: Option<&str>) -> Session {
    Session {
        id: Uuid::new_v4(),
        name: name.into(),
        group,
        branch: branch.map(String::from),
        base: Some("origin/main".into()),
        worktree: None,
        created_at: format::now() - 86_400,
        paused: false,
    }
}

use crate::format;

fn status(activity: Activity, ago: i64, detail: Option<&str>, last: Option<&str>) -> Status {
    Status {
        activity,
        at: format::now() - ago,
        detail: detail.map(String::from),
        pending_tool: None,
        last_message: last.map(String::from),
        prompted: true,
        resume_id: None,
        conversations: vec![],
    }
}

fn proj(p: &str) -> Group {
    Group::Project(PathBuf::from(p))
}

fn fixture() -> App {
    let c = "/r/consultation";
    let mut sessions = vec![
        sess("confluence", Group::Global, None),
        sess("squad clone", proj(c), Some("elim/squad-clone")),
        sess("vet partner", proj(c), Some("elim/vet-partner")),
        sess("procedure flags", proj(c), Some("el/proc-flags")),
        sess("vet radar dive", proj(c), Some("elim/vet-radar")),
        sess(
            "wording followup",
            proj("/r/consult-ds"),
            Some("elim/wording"),
        ),
        sess(
            "ezyvet-deepdive",
            proj("/r/docker-env"),
            Some("elim/ezyvet-deep"),
        ),
    ];
    sessions[6].paused = true;
    let state = State {
        groups: vec![],
        projects: ["consultation", "consult-ds", "org", "docker-env"]
            .iter()
            .map(|n| Project::new(PathBuf::from(format!("/r/{n}"))))
            .collect(),
        sessions,
    };
    let ids: Vec<Uuid> = state.sessions.iter().map(|s| s.id).collect();
    let mut app = App::new(state, "/h".into(), "/h".into());
    app.statuses.insert(
        ids[0],
        status(Activity::Idle, 2 * 86_400, None, Some("found the runbook")),
    );
    app.statuses.insert(
        ids[1],
        status(Activity::Running, 12, Some("Write gen_layout.py"), None),
    );
    app.statuses.insert(
        ids[2],
        status(
            Activity::Waiting,
            180,
            Some("needs permission: Edit ReferralSummary.tsx"),
            None,
        ),
    );
    app.statuses.insert(
        ids[3],
        status(Activity::Running, 1, Some("Bash(pnpm test)"), None),
    );
    app.statuses.insert(
        ids[4],
        status(
            Activity::Idle,
            86_400,
            None,
            Some("summarised how vet radar reads notes"),
        ),
    );
    app.statuses.insert(
        ids[5],
        status(
            Activity::Waiting,
            1200,
            Some("Should I open a PR against main?"),
            None,
        ),
    );
    app.stats.insert(ids[2], (214, 37));
    app.prs.insert(ids[2], "!961".into());
    app.selection = Some(crate::app::Selection::Session(ids[2]));
    app.sync_selection();
    app
}

fn render(app: &App, w: u16, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, app, &labels)).unwrap();
    let buf = t.backend().buffer().clone();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect()
}

fn style_of(app: &App, w: u16, h: u16, needle: &str) -> ratatui::style::Style {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, app, &labels)).unwrap();
    let buf = t.backend().buffer().clone();
    for y in 0..h {
        let line: Vec<String> = (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect();
        let joined = line.concat();
        if let Some(byte) = joined.find(needle) {
            let col = joined[..byte].chars().count() as u16;
            return buf[(col, y)].style();
        }
    }
    panic!("{needle:?} not on screen");
}

fn marked(app: &App, w: u16, h: u16, needle: &str) -> bool {
    use ratatui::style::{Color, Modifier};
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, app, &labels)).unwrap();
    let buf = t.backend().buffer().clone();
    for y in 0..h {
        let cells: Vec<String> = (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect();
        let joined = cells.concat();
        let Some(byte) = joined.find(needle) else {
            continue;
        };
        let col = joined[..byte].chars().count() as u16;
        let at = &buf[(col, y)];
        let marker = (0..col).any(|x| {
            let c = &buf[(x, y)];
            c.symbol() == "▌" && c.fg == Color::Cyan
        });
        return marker && at.modifier.contains(Modifier::BOLD) && at.bg != Color::Cyan;
    }
    false
}

fn screen(lines: &[String]) -> String {
    lines.join("\n")
}

const HOME_FOOTER: &str = "enter attach  ·  n new  ·  r rename  ·  / filter  ·  ? help";
const DASH_FOOTER: &str = "enter attach  ·  / filter  ·  ? help";

#[test]
fn home_shows_groups_and_footer() {
    let lines = render(&fixture(), 120, 30);
    let s = screen(&lines);
    assert!(s.contains("consultation"), "{s}");
    assert!(s.contains("◎ vet partner"), "{s}");
    assert!(s.contains("◎ 2 waiting"), "{s}");
    assert!(lines[0].starts_with("┌ koketang "), "{}", lines[0]);
    assert!(lines[29].contains(HOME_FOOTER), "{}", lines[29]);
    let global = lines.iter().position(|l| l.contains("global")).unwrap();
    let consult = lines
        .iter()
        .position(|l| l.contains("▾ consultation"))
        .unwrap();
    assert!(global < consult);
}

#[test]
fn preview_shows_header_and_tail() {
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    let pane: String = (1..=80).map(|i| format!("line {i}\n")).collect::<String>() + "\n\n\n";
    app.previews.insert(id, pane);
    let lines = render(&app, 120, 30);
    let s = screen(&lines);
    assert!(s.contains("line 80"), "{s}");
    assert!(!s.contains("line 1 "), "{s}");
}

#[test]
fn home_hides_preview_when_narrow() {
    let s = screen(&render(&fixture(), 90, 30));
    assert!(!s.contains("elim/vet-partner"), "{s}");
    assert!(s.contains("vet partner"));
}

#[test]
fn empty_state_placeholder() {
    let app = App::new(State::default(), "/h".into(), "/h".into());
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("n start a session  ·  A add a project"), "{s}");
    assert!(!s.contains("waiting"));
}

#[test]
fn collapsed_group_shows_arrow() {
    let mut app = fixture();
    app.collapsed.insert(proj("/r/org"));
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("▸ org"), "{s}");
}

#[test]
fn expanded_group_shows_down_chevron_in_the_same_column() {
    let mut app = fixture();
    let open = render(&app, 120, 30);
    app.collapsed.insert(proj("/r/consultation"));
    let shut = render(&app, 120, 30);
    let col = |lines: &[String], needle: &str| {
        lines
            .iter()
            .find_map(|l| l.find(needle).map(|b| l[..b].chars().count()))
            .unwrap()
    };
    assert_eq!(col(&open, "▾ consultation"), col(&shut, "▸ consultation"));
}

#[test]
fn dashboard_waiting_first() {
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    let lines = render(&app, 160, 30);
    assert!(
        lines[8].contains("live   killed  ─ [7] · sort status"),
        "{}",
        lines[8]
    );
    assert!(!lines[0].contains("dashboard"), "{}", lines[0]);
    let header = lines
        .iter()
        .position(|l| l.contains("NAME") && l.contains("LAST"))
        .unwrap();
    let first = &lines[header + 1];
    assert!(first.contains("vet partner"), "{first}");
    assert!(
        first.contains("needs permission: Edit ReferralSummary.tsx"),
        "{first}"
    );
    assert!(first.contains("+214 −37"), "{first}");
    assert!(first.contains("!961"), "{first}");
    assert!(lines[29].contains(DASH_FOOTER), "{}", lines[29]);
    let s = screen(&lines);
    assert!(s.contains("◐ 2 running"), "{s}");
    assert!(s.contains("◎ 2 waiting"));
    assert!(s.contains("● 2 idle"));
    assert!(s.contains("○ 1 paused"));
    assert!(s.contains("+214 −37   1 PR"), "{s}");
    let paused = lines
        .iter()
        .find(|l| l.contains("ezyvet-deepdive"))
        .unwrap();
    assert!(
        paused.trim_end_matches(['│', ' ']).ends_with("paused"),
        "{paused}"
    );
}

#[test]
fn long_names_truncate() {
    let mut app = fixture();
    let long = "a".repeat(60);
    app.state.sessions[1].name = long.clone();
    let s = screen(&render(&app, 120, 30));
    assert!(!s.contains(&long));
    assert!(s.contains(&format!("{}…", "a".repeat(10))), "{s}");
}

#[test]
fn missing_worktree_shows_gone() {
    let mut app = fixture();
    app.state.sessions[4].worktree = Some("/nonexistent/koketang/wt".into());
    let lines = render(&app, 120, 30);
    let row = lines.iter().find(|l| l.contains("vet radar dive")).unwrap();
    assert!(row.contains("gone"), "{row}");
}

#[test]
fn in_place_sessions_are_marked_on_home_and_dashboard() {
    let mut app = fixture();
    app.state.sessions[4].branch = None;
    app.state.sessions[4].worktree = Some("/".into());
    let lines = render(&app, 120, 30);
    let row = lines.iter().find(|l| l.contains("vet radar dive")).unwrap();
    assert!(row.contains(" ⌂ ● vet radar dive"), "{row}");
    let other = lines.iter().find(|l| l.contains("vet partner")).unwrap();
    assert!(!other.contains('⌂'), "{other}");
    app.screen = Screen::Sessions;
    app.sync_selection();
    let lines = render(&app, 160, 30);
    let row = lines.iter().find(|l| l.contains("vet radar dive")).unwrap();
    assert!(row.contains("⌂ project folder"), "{row}");
}

#[test]
fn creating_session_shows_ellipsis() {
    let mut app = fixture();
    let id = app.state.sessions[4].id;
    app.creating.insert(id);
    let lines = render(&app, 120, 30);
    let row = lines.iter().find(|l| l.contains("vet radar dive")).unwrap();
    assert!(row.contains("… vet radar dive"), "{row}");
    assert_eq!(
        style_of(&app, 120, 30, "… vet radar dive").fg,
        Some(ratatui::style::Color::Green)
    );
}

#[test]
fn global_row_on_dashboard() {
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    let lines = render(&app, 160, 30);
    let header = lines
        .iter()
        .find(|l| l.contains("NAME") && l.contains("LAST"))
        .unwrap();
    let row = lines.iter().find(|l| l.contains("confluence")).unwrap();
    let col = |name: &str| header.chars().collect::<String>().find(name).unwrap();
    let chars: Vec<char> = row.chars().collect();
    let hchars: String = header.clone();
    let at = |byte: usize| hchars[..byte].chars().count();
    let (repo, branch, age) = (at(col("REPO")), at(col("BRANCH")), at(col("AGE")));
    let cell = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    assert_eq!(cell(repo, branch).trim(), "global", "{row}");
    assert_eq!(cell(branch, age).trim(), "", "{row}");
}

#[test]
fn flash_replaces_footer() {
    let mut app = fixture();
    app.flash("project has sessions");
    let lines = render(&app, 120, 30);
    assert!(lines[29].contains("project has sessions"));
    assert!(!lines[29].contains("enter attach"));
}

#[test]
fn filter_line_while_typing() {
    let mut app = fixture();
    app.filter = Some(LineInput::new("vet"));
    app.filter_editing = true;
    app.sync_selection();
    let lines = render(&app, 120, 30);
    assert!(lines[29].contains("/vet"), "{}", lines[29]);
    assert!(!screen(&lines).contains("squad clone"));
}

#[test]
fn dialogs_render() {
    let mut app = fixture();
    let id = app.state.sessions[2].id;
    app.dialog = Some(Dialog::ConfirmKill {
        id,
        plan: KillPlan {
            uncommitted: vec!["src/a.rs".into(), "notes.txt".into()],
            keep_branch: true,
            warnings: vec![],
        },
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("kill vet partner"), "{s}");
    assert!(s.contains("src/a.rs"), "{s}");
    assert!(s.contains("elim/vet-partner is kept"), "{s}");
    app.dialog = Some(Dialog::ConfirmKill {
        id,
        plan: KillPlan {
            uncommitted: vec![],
            keep_branch: true,
            warnings: vec!["project folder is missing".into()],
        },
    });
    assert!(screen(&render(&app, 120, 30)).contains("project folder is missing"));
    app.dialog = Some(Dialog::Help);
    let s = screen(&render(&app, 120, 40));
    assert!(s.contains("ctrl-q"), "{s}");
    assert!(s.contains("fold, or a session's git"), "{s}");
    app.dialog = Some(Dialog::NewSession {
        group: proj("/r/consultation"),
        input: LineInput::new("new idea"),
        in_place: false,
        todo: None,
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("new session in consultation"), "{s}");
    assert!(s.contains("new idea"), "{s}");
    assert!(s.contains(" worktree    ⌂ project folder "), "{s}");
    assert!(s.contains("Gets its own branch and folder."), "{s}");
    app.dialog = Some(Dialog::NewSession {
        group: proj("/r/consultation"),
        input: LineInput::new("new idea"),
        in_place: true,
        todo: None,
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("Works directly in the project folder."), "{s}");
    assert!(s.contains("Killing it leaves the folder as is."), "{s}");
    assert!(!s.contains("already working here"), "{s}");
}

#[test]
fn in_place_popup_warns_about_sessions_sharing_the_folder() {
    let mut app = fixture();
    let dialog = |in_place| {
        Some(Dialog::NewSession {
            group: proj("/r/consultation"),
            input: LineInput::new("new idea"),
            in_place,
            todo: None,
        })
    };
    for i in [3, 4] {
        app.state.sessions[i].branch = None;
        app.state.sessions[i].worktree = Some("/".into());
    }
    app.dialog = dialog(false);
    let worktree = render(&app, 120, 30);
    assert!(!screen(&worktree).contains("already working here"));
    app.dialog = dialog(true);
    let in_place = render(&app, 120, 30);
    let s = screen(&in_place);
    assert!(s.contains("2 sessions are already working here."), "{s}");
    let bottom = |lines: &[String]| lines.iter().rposition(|l| l.contains("esc cancel"));
    assert_eq!(bottom(&worktree), bottom(&in_place));
    app.state.sessions[3].branch = Some("el/proc-flags".into());
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("vet radar dive is already working here."), "{s}");
}

fn kill_dialog(app: &mut App) {
    let id = app.state.sessions[2].id;
    app.dialog = Some(Dialog::ConfirmKill {
        id,
        plan: KillPlan {
            uncommitted: vec![],
            keep_branch: false,
            warnings: vec![],
        },
    });
}

#[test]
fn kill_dialog_is_drawn_in_red() {
    use ratatui::style::{Color, Modifier};
    let mut app = fixture();
    kill_dialog(&mut app);
    let title = style_of(&app, 120, 30, "kill vet partner?");
    assert_eq!(title.fg, Some(Color::Red));
    assert!(
        title
            .add_modifier
            .contains(Modifier::BOLD | Modifier::REVERSED)
    );
    let lines = render(&app, 120, 30);
    let y = lines
        .iter()
        .position(|l| l.contains("kill vet partner?"))
        .unwrap();
    let byte = lines[y].find("kill vet partner?").unwrap();
    let x = lines[y][..byte].chars().count() - 2;
    assert_eq!(lines[y + 1].chars().nth(x), Some('│'));
    let mut t = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, &app, &labels)).unwrap();
    assert_eq!(
        t.backend().buffer()[(x as u16, y as u16 + 1)].fg,
        Color::Red
    );
    assert_eq!(style_of(&app, 120, 30, "y kill").fg, Some(Color::Red));
}

#[test]
fn delete_dialog_stands_apart_from_the_kill_dialog() {
    use ratatui::style::{Color, Modifier};
    let (mut app, id) = with_history();
    app.dialog = Some(Dialog::DeleteRecord {
        id,
        input: LineInput::new("del"),
    });
    let lines = render(&app, 120, 30);
    let s = screen(&lines);
    for want in [
        "Deletes the record of permissions from koketang.",
        "This can't be undone.",
        "Gone   name, repo, branch, cost, conversation link",
        "Kept   Claude's transcript, the all-time cost",
        "type delete to confirm",
        "enter delete  ·  esc cancel",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    let pill = style_of(&app, 120, 30, "delete forever");
    assert_eq!(pill.fg, Some(Color::Red));
    assert!(
        pill.add_modifier
            .contains(Modifier::BOLD | Modifier::REVERSED)
    );
    let y = lines
        .iter()
        .position(|l| l.contains("delete forever"))
        .unwrap();
    assert!(lines[y].contains("╔"), "{}", lines[y]);
    assert!(lines[y + 1].contains("║"), "{}", lines[y + 1]);
    assert_eq!(cell_after(&app, 120, 30, "╔", 0).fg, Some(Color::Red));
    assert_eq!(style_of(&app, 120, 30, "Gone").fg, Some(Color::Red));
    assert_eq!(style_of(&app, 120, 30, "Kept").fg, Some(Color::Green));
    assert_eq!(style_of(&app, 120, 30, "enter delete").fg, Some(Color::Red));
    let input = lines
        .iter()
        .position(|l| l.contains("type delete"))
        .unwrap()
        + 1;
    assert!(lines[input].contains("del"), "{}", lines[input]);
    let mut t = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, &app, &labels)).unwrap();
    let byte = lines[input].find("del").unwrap();
    let x = lines[input][..byte].chars().count() as u16 + 3;
    t.backend_mut().assert_cursor_position((x, input as u16));
}

fn cell_after(app: &App, w: u16, h: u16, needle: &str, dx: u16) -> ratatui::style::Style {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, app, &labels)).unwrap();
    let buf = t.backend().buffer().clone();
    for y in 0..h {
        let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect();
        if let Some(byte) = line.find(needle) {
            let col = line[..byte].chars().count() as u16 + dx;
            return buf[(col, y)].style();
        }
    }
    panic!("{needle:?} not on screen");
}

#[test]
fn popup_titles_are_pills_like_the_tabs() {
    use ratatui::style::{Color, Modifier};
    let mut app = fixture();
    app.dialog = Some(Dialog::NewSession {
        group: Group::Global,
        input: LineInput::new("x"),
        in_place: false,
        todo: None,
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("┌ new global session ──"), "{s}");
    let pill = cell_after(&app, 120, 30, "┌ new global session ", 1);
    assert!(
        pill.add_modifier
            .contains(Modifier::BOLD | Modifier::REVERSED)
    );
    let after = cell_after(&app, 120, 30, "┌ new global session ", 22);
    assert!(!after.add_modifier.contains(Modifier::REVERSED));
    assert_eq!(after.fg, Some(Color::Cyan));
    assert!(!s.contains('▒'));
}

#[test]
fn popup_tint_mixes_the_background_toward_the_text() {
    use ratatui::style::Color;
    assert_eq!(
        crate::ui::popup_tint((250, 250, 250), (30, 30, 30)),
        Color::Rgb(219, 219, 219)
    );
    assert_eq!(
        crate::ui::popup_tint((20, 20, 20), (220, 220, 220)),
        Color::Rgb(48, 48, 48)
    );
}

#[test]
fn dim_tone_sits_between_background_and_text() {
    use ratatui::style::Color;
    assert_eq!(
        crate::ui::dim_tone((250, 250, 250), (30, 30, 30)),
        Color::Rgb(118, 118, 118)
    );
    assert_eq!(
        crate::ui::dim_tone((20, 20, 20), (220, 220, 220)),
        Color::Rgb(140, 140, 140)
    );
}

#[test]
fn popups_fill_with_the_tint_when_known() {
    use ratatui::style::Color;
    let mut app = fixture();
    app.dialog = Some(Dialog::Help);
    let inside = |app: &App| cell_after(app, 120, 40, "┌ help ", 0).bg;
    let padding = |app: &App| {
        let lines = render(app, 120, 40);
        let y = lines.iter().position(|l| l.contains("┌ help ")).unwrap();
        let byte = lines[y].find("┌ help ").unwrap();
        let x = lines[y][..byte].chars().count() as u16 + 1;
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        let labels = app.labels();
        t.draw(|f| draw(f, app, &labels)).unwrap();
        t.backend().buffer()[(x, y as u16 + 1)].bg
    };
    assert_eq!(padding(&app), Color::Reset);
    app.palette = Some(crate::ui::Palette {
        popup: Color::Rgb(232, 232, 232),
        ..crate::ui::Palette::new((250, 250, 250), (30, 30, 30))
    });
    assert_eq!(padding(&app), Color::Rgb(232, 232, 232));
    assert_eq!(inside(&app), Some(Color::Rgb(232, 232, 232)));
    assert_ne!(
        style_of(&app, 120, 40, "sessions [7]").bg,
        Some(Color::Rgb(232, 232, 232))
    );
}

#[test]
fn dialogs_fade_the_screen_behind_them() {
    use ratatui::style::{Color, Modifier};
    let mut app = fixture();
    let plain = style_of(&app, 120, 30, "sessions [7]");
    assert!(plain.add_modifier.contains(Modifier::BOLD));
    kill_dialog(&mut app);
    let behind = style_of(&app, 120, 30, "sessions [7]");
    assert_eq!(behind.fg, Some(Color::DarkGray));
    assert_eq!(behind.bg, Some(Color::Reset));
    assert!(behind.add_modifier.is_empty());
    assert_ne!(
        style_of(&app, 120, 30, "Stops Claude").fg,
        Some(Color::DarkGray)
    );
    let palette = crate::ui::Palette::new((250, 250, 250), (30, 30, 30));
    app.palette = Some(palette);
    let behind = style_of(&app, 120, 30, "sessions [7]");
    assert_eq!(behind.fg, Some(palette.backdrop));
}

#[test]
fn dialogs_cast_a_shadow_when_the_palette_is_known() {
    use ratatui::style::Color;
    let shade = Color::Rgb(180, 180, 180);
    let mut app = fixture();
    kill_dialog(&mut app);
    let (buf, popup) = popup_of(&app, "┌ kill ");
    assert_ne!(buf[(popup.right(), popup.y + 1)].bg, shade);
    app.palette = Some(crate::ui::Palette {
        shadow: shade,
        ..crate::ui::Palette::new((250, 250, 250), (30, 30, 30))
    });
    let (buf, popup) = popup_of(&app, "┌ kill ");
    let (right, below) = (popup.right(), popup.bottom());
    assert_ne!(buf[(right, popup.y)].bg, shade, "starts a row down");
    assert_eq!(buf[(right + 1, popup.y + 1)].bg, shade, "right edge");
    assert_ne!(buf[(popup.x, below)].bg, shade, "starts two columns in");
    assert_eq!(buf[(popup.x + 2, below)].bg, shade, "bottom edge");
}

fn popup_of(app: &App, title: &str) -> (ratatui::buffer::Buffer, ratatui::layout::Rect) {
    let (w, h) = (120, 30);
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, app, &labels)).unwrap();
    let buf = t.backend().buffer().clone();
    let row = |y: u16| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>();
    let top = (0..h).find(|&y| row(y).contains(title)).unwrap();
    let line = row(top);
    let left = line[..line.find(title).unwrap()].chars().count() as u16;
    let right = (left..w).find(|&x| buf[(x, top)].symbol() == "┐").unwrap();
    let bottom = (top..h).find(|&y| buf[(left, y)].symbol() == "└").unwrap();
    let rect = ratatui::layout::Rect::new(left, top, right - left + 1, bottom - top + 1);
    (buf, rect)
}

#[test]
fn backdrop_fades_further_than_dim_text() {
    use ratatui::style::Color;
    assert_eq!(
        crate::ui::backdrop_tone((250, 250, 250), (30, 30, 30)),
        Color::Rgb(173, 173, 173)
    );
    assert_eq!(
        crate::ui::backdrop_tone((20, 20, 20), (220, 220, 220)),
        Color::Rgb(90, 90, 90)
    );
}

#[test]
fn shadow_tone_darkens_in_both_themes() {
    use ratatui::style::Color;
    assert_eq!(
        crate::ui::shadow_tone((250, 250, 250), (30, 30, 30)),
        Color::Rgb(162, 162, 162)
    );
    assert_eq!(
        crate::ui::shadow_tone((20, 20, 20), (220, 220, 220)),
        Color::Rgb(10, 10, 10)
    );
}

#[test]
fn dialogs_have_breathing_room() {
    let mut app = fixture();
    kill_dialog(&mut app);
    let lines = render(&app, 120, 30);
    let y = lines
        .iter()
        .position(|l| l.contains("kill vet partner?"))
        .unwrap();
    assert!(!lines[y + 1].contains("Stops Claude"), "{}", lines[y + 1]);
    assert!(lines[y + 2].contains("Stops Claude"), "{}", lines[y + 2]);
}

#[test]
fn clean_worktrees_show_no_diff() {
    let mut app = fixture();
    let id = app.state.sessions[2].id;
    app.stats.insert(id, (0, 0));
    let lines = render(&app, 120, 40);
    let details = lines
        .iter()
        .map(|l| l.chars().take(42).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!details.contains("diff "), "{details}");
    app.screen = Screen::Sessions;
    app.sync_selection();
    let lines = render(&app, 160, 30);
    let row = lines.iter().find(|l| l.contains("vet partner")).unwrap();
    assert!(!row.contains("+0"), "{row}");
}

#[test]
fn dashboard_header_shows_the_sort_with_a_chevron() {
    use crate::dash::{Col, Sort};
    use ratatui::style::Color;
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    let s = screen(&render(&app, 160, 30));
    assert!(s.contains("sort status ▴"), "{s}");
    assert_eq!(style_of(&app, 160, 30, "ST ▴").fg, Some(Color::Cyan));
    app.sort = Sort {
        col: Col::Active,
        desc: true,
    };
    let s = screen(&render(&app, 160, 30));
    assert!(s.contains("ACTIVE ▾ LAST"), "{s}");
    assert!(s.contains("sort active ▾"), "{s}");
    assert_eq!(style_of(&app, 160, 30, "ACTIVE ▾").fg, Some(Color::Cyan));
    assert_ne!(style_of(&app, 160, 30, "NAME").fg, Some(Color::Cyan));
    assert!(s.contains("ST   NAME"), "{s}");
    app.sort = Sort {
        col: Col::Age,
        desc: false,
    };
    let s = screen(&render(&app, 160, 30));
    assert!(s.contains("AGE ▴ ACTIVE"), "{s}");
}

#[test]
fn dashboard_header_cursor_highlights_its_column() {
    use crate::dash::Col;
    use ratatui::style::{Color, Modifier};
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    assert!(!marked(&app, 160, 30, "NAME"));
    app.header = Some(Col::Name);
    let name = style_of(&app, 160, 30, "NAME");
    assert_eq!((name.fg, name.bg), (Some(Color::Cyan), Some(Color::Reset)));
    assert!(
        name.add_modifier
            .contains(Modifier::UNDERLINED | Modifier::BOLD)
    );
    assert!(
        !style_of(&app, 160, 30, "REPO")
            .add_modifier
            .contains(Modifier::UNDERLINED)
    );
    let lines = render(&app, 160, 30);
    let header = lines.iter().find(|l| l.contains("NAME")).unwrap();
    assert!(header.trim_start_matches('│').starts_with('▌'), "{header}");
    let bars = lines.iter().filter(|l| l.contains('▌')).count();
    assert_eq!(bars, 1, "{}", screen(&lines));
}

#[test]
fn header_shows_the_all_time_cost_once_sessions_were_killed() {
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    app.costs.insert(id, 1.8);
    let header = screen(&render(&app, 140, 30)[..6]);
    assert!(header.contains("cost      $1.80"), "{header}");
    assert!(!header.contains("all time"), "{header}");
    app.spent = 10.0;
    let header = screen(&render(&app, 140, 30)[..6]);
    assert!(
        header.contains("cost      $1.80 · $11.80 all time"),
        "{header}"
    );
}

#[test]
fn dashboard_costs_are_right_aligned() {
    let mut app = fixture();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    app.costs.insert(ids[1], 136.0);
    app.costs.insert(ids[2], 21.74);
    app.costs.insert(ids[3], 0.5);
    app.screen = Screen::Sessions;
    app.sync_selection();
    let lines = render(&app, 160, 30);
    let end = |needle: &str| {
        let l = lines.iter().find(|l| l.contains(needle)).unwrap();
        let byte = l.find(needle).unwrap() + needle.len();
        l[..byte].chars().count()
    };
    assert_eq!(end("$136"), end("$21.74"));
    assert_eq!(end("$0.50"), end("$21.74"));
    assert_eq!(end("COST"), end("$21.74"));
}

fn with_history() -> (App, Uuid) {
    let mut app = fixture();
    let now = format::now();
    let k = |name: &str, killed: i64, cost: Option<f64>| crate::history::Killed {
        id: Uuid::new_v4(),
        name: name.into(),
        group: proj("/r/consultation"),
        branch: Some(format!("el/{name}")),
        branch_kept: false,
        created_at: killed - 86_400,
        killed_at: killed,
        cost,
        conversations: vec![],
    };
    let permissions = k("permissions", now - 7200, Some(0.52));
    let id = permissions.id;
    app.history = vec![k("admin stuff", now - 86_400, Some(12.75)), permissions];
    app.screen = Screen::Sessions;
    app.view = View::Killed;
    app.sync_selection();
    (app, id)
}

#[test]
fn history_tab_lists_killed_sessions() {
    let (app, _) = with_history();
    let lines = render(&app, 150, 30);
    let s = screen(&lines);
    assert!(lines[6].contains("3 sessions"), "{}", lines[6]);
    assert!(s.contains("live   killed  ─ [2] · sort killed ▴"), "{s}");
    assert!(s.contains("$13.27 spent by 2 killed sessions"), "{s}");
    assert!(
        s.contains("tab conversation  ·  x delete  ·  / filter"),
        "{s}"
    );
    let header = lines.iter().find(|l| l.contains("NAME")).unwrap();
    assert!(header.contains("KILLED ▴"), "{header}");
    for col in ["REPO", "BRANCH", "COST", "LIVED", "KILLED"] {
        assert!(header.contains(col), "{col}\n{header}");
    }
    assert!(!header.contains("LAST"), "{header}");
    let first = lines
        .iter()
        .position(|l| l.contains("permissions"))
        .unwrap();
    let second = lines
        .iter()
        .position(|l| l.contains("admin stuff"))
        .unwrap();
    assert!(first < second, "{s}");
    let end = |needle: &str| {
        let l = lines.iter().find(|l| l.contains(needle)).unwrap();
        l[..l.find(needle).unwrap() + needle.len()].chars().count()
    };
    assert_eq!(end("$0.52"), end("$12.75"));
    assert!(marked(&app, 150, 30, "permissions"));
}

#[test]
fn history_tab_explains_itself_when_empty() {
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.view = View::Killed;
    app.sync_selection();
    let s = screen(&render(&app, 150, 30));
    assert!(s.contains("No killed sessions yet"), "{s}");
}

#[test]
fn tab_swaps_the_table_for_the_conversation() {
    use crate::transcript::Entry;
    use ratatui::style::Modifier;
    let (mut app, id) = with_history();
    let reversed = |app: &App, needle: &str| {
        style_of(app, 150, 30, needle)
            .add_modifier
            .contains(Modifier::REVERSED)
    };
    let lines = render(&app, 150, 30);
    let title = lines.iter().find(|l| l.contains("live   killed")).unwrap();
    assert!(title.contains("killed  ─ [2]"), "{title}");
    assert!(!title.contains("conversation"), "{title}");
    assert!(reversed(&app, " killed "));
    app.convo = Some(id);
    let lines = render(&app, 150, 30);
    let s = screen(&lines);
    let title = lines
        .iter()
        .find(|l| l.contains("live   killed   conversation"))
        .unwrap();
    assert!(title.contains("conversation  ─ permissions"), "{title}");
    assert!(!reversed(&app, " killed "));
    assert!(reversed(&app, " conversation "));
    assert!(!s.contains("admin stuff is done"), "{s}");
    assert!(!s.contains("LIVED"), "{s}");
    assert!(s.contains("loading…"), "{s}");
    app.transcripts.insert(
        id,
        Ok(vec![
            Entry::Prompt("what is this permission group?".into()),
            Entry::Tool("Bash(ls)".into()),
            Entry::Tool("Read(User.php)".into()),
            Entry::Reply("A permission group is a role.".into()),
            Entry::Divider,
            Entry::Prompt("why am i not included?".into()),
        ]),
    );
    let lines = render(&app, 150, 30);
    let s = screen(&lines);
    for want in [
        "❯ what is this permission group?",
        "· Bash(ls)",
        "· Read(User.php)",
        "● A permission group is a role.",
        "── /clear ──",
        "❯ why am i not included?",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    let tool = lines.iter().position(|l| l.contains("· Bash(ls)")).unwrap();
    assert!(lines[tool + 1].contains("· Read(User.php)"), "{s}");
    assert!(s.contains("tab back"), "{s}");
}

#[test]
fn sub_tabs_light_up_when_focused() {
    use ratatui::style::Color;
    let (mut app, _) = with_history();
    assert_ne!(style_of(&app, 150, 30, " killed ").bg, Some(Color::Cyan));
    app.subtabs_focused = true;
    let s = screen(&render(&app, 150, 30));
    assert_eq!(style_of(&app, 150, 30, " killed ").bg, Some(Color::Cyan));
    assert!(s.contains("h l live or killed"), "{s}");
    assert!(!marked(&app, 150, 30, "permissions"));
}

#[test]
fn the_conversation_scrolls_within_its_box() {
    use crate::transcript::Entry;
    let (mut app, id) = with_history();
    app.convo = Some(id);
    let entries = (0..40)
        .map(|i| Entry::Reply(format!("reply {i}")))
        .collect();
    app.transcripts.insert(id, Ok(entries));
    let s = screen(&render(&app, 150, 30));
    assert!(s.contains("reply 0"), "{s}");
    assert!(app.convo_max.get() > 0);
    app.convo_scroll = 4;
    let s = screen(&render(&app, 150, 30));
    assert!(!s.contains("reply 0 "), "{s}");
    assert!(s.contains("reply 2"), "{s}");
    app.convo_scroll = usize::MAX;
    let s = screen(&render(&app, 150, 30));
    assert!(s.contains("reply 39"), "{s}");
}

fn gap_after(lines: &[String], active: &str, next: &str) -> usize {
    let line = lines
        .iter()
        .find(|l| l.contains(active) && l.contains(next))
        .unwrap_or_else(|| panic!("{active:?} and {next:?} on one line"));
    let end = line[..line.find(active).unwrap() + active.len()]
        .chars()
        .count();
    let start = line[..line.find(next).unwrap()].chars().count();
    start - end
}

#[test]
fn every_tab_row_shares_one_style() {
    use ratatui::style::{Color, Modifier};
    let home = fixture();
    let lines = render(&home, 150, 30);
    let top = gap_after(&lines, "1 home", "2 dashboard");
    assert_eq!(gap_after(&lines, "preview", "git"), top);
    assert_eq!(style_of(&home, 150, 30, "git ").fg, Some(Color::Reset));
    assert!(lines.iter().any(|l| l.contains("git  ─ vet partner")));

    let (mut hist, id) = with_history();
    let lines = render(&hist, 150, 30);
    assert_eq!(gap_after(&lines, "live", "killed"), top);
    let title = lines.iter().find(|l| l.contains("live   killed")).unwrap();
    assert!(title.contains("killed  ─ [2] "), "{title}");
    assert_eq!(style_of(&hist, 150, 30, "[2] ").fg, Some(Color::Yellow));
    let inactive = style_of(&hist, 150, 30, "live ");
    assert_eq!(inactive.fg, Some(Color::Reset));
    assert!(!inactive.add_modifier.contains(Modifier::REVERSED));
    hist.convo = Some(id);
    let lines = render(&hist, 150, 30);
    assert_eq!(gap_after(&lines, "killed", "conversation"), top);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("conversation  ─ permissions "))
    );
    let killed = style_of(&hist, 150, 30, "killed ");
    assert_eq!(killed.fg, Some(Color::Reset));
    assert!(!killed.add_modifier.contains(Modifier::REVERSED));
}

fn columns(lines: &[String], row_has: &str, words: &[&str]) -> Vec<usize> {
    let line = lines.iter().find(|l| l.contains(row_has)).unwrap();
    words
        .iter()
        .map(|w| line[..line.find(w).unwrap()].chars().count())
        .collect()
}

#[test]
fn tab_labels_stay_put_when_the_active_tab_changes() {
    let mut app = fixture();
    let words = ["home", "dashboard", "sessions"];
    let home = columns(&render(&app, 150, 30), "3 sessions", &words);
    for screen in [Screen::Dashboard, Screen::Sessions] {
        app.screen = screen;
        app.sync_selection();
        assert_eq!(columns(&render(&app, 150, 30), "3 sessions", &words), home);
    }
    let (mut hist, id) = with_history();
    let words = ["live", "killed"];
    let table = columns(&render(&hist, 150, 30), "live   killed", &words);
    hist.convo = Some(id);
    assert_eq!(
        columns(&render(&hist, 150, 30), "live   killed", &words),
        table
    );
    hist.convo = None;
    hist.view = View::Live;
    hist.sync_selection();
    assert_eq!(
        columns(&render(&hist, 150, 30), "live   killed", &words),
        table
    );
    let open = with_git_view();
    let words = ["preview", "git "];
    assert_eq!(
        columns(&render(&fixture(), 150, 30), "preview", &words),
        columns(&render(&open, 150, 30), "preview", &words)
    );
}

#[test]
fn long_input_scrolls_to_cursor() {
    let mut app = fixture();
    let path = format!("~/{}the-end", "deep/".repeat(20));
    app.dialog = Some(Dialog::AddProject {
        input: LineInput::new(path),
        selected: 0,
        group: None,
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("deep/the-end"), "{s}");
}

#[test]
fn tiny_terminal_does_not_panic() {
    let id = Uuid::new_v4();
    let dialogs = [
        None,
        Some(Dialog::Help),
        Some(Dialog::AddProject {
            input: LineInput::new("~/code/a/very/long/path/that/keeps/going/and/going"),
            selected: 0,
            group: None,
        }),
        Some(Dialog::Rename {
            id,
            input: LineInput::new("x"),
        }),
        Some(Dialog::NewSession {
            group: Group::Global,
            input: LineInput::new("蟹🦀"),
            in_place: false,
            todo: None,
        }),
        Some(Dialog::ConfirmKill {
            id,
            plan: KillPlan {
                uncommitted: (0..20).map(|i| format!("f{i}")).collect(),
                keep_branch: false,
                warnings: vec![],
            },
        }),
    ];
    for screen_kind in [Screen::Home, Screen::Sessions] {
        for d in &dialogs {
            for (w, h) in [(40, 10), (1, 1), (2, 3), (100, 5), (120, 30)] {
                let mut app = fixture();
                app.screen = screen_kind;
                app.dialog = d.clone();
                app.filter = Some(LineInput::new("v"));
                app.filter_editing = true;
                app.previews.insert(
                    app.state.sessions[2].id,
                    "\u{1b}[31mred\u{1b}[0m\n".repeat(80),
                );
                render(&app, w, h);
            }
        }
    }
}

#[test]
fn heading_selected_shows_its_todos_without_a_cursor() {
    let mut app = fixture();
    app.selection = Some(crate::app::Selection::Heading(proj("/r/consultation")));
    app.sync_selection();
    let out = screen(&render(&app, 120, 30));
    let right: String = render(&app, 120, 30)
        .iter()
        .map(|l| l.chars().skip(37).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        right.contains("todos") && right.contains("consultation"),
        "{out}"
    );
    assert!(!right.contains("preview"), "{out}");
    assert!(right.contains("no todos yet"), "{out}");
    for hint in ["l todos", "tab fold", "n new session"] {
        assert!(out.contains(hint), "{hint}\n{out}");
    }
    app.todos = vec![crate::todo::Todo::new(
        "dim the picker",
        proj("/r/consultation"),
        None,
        0,
    )];
    assert!(screen(&render(&app, 120, 30)).contains("□ dim the picker"));
    assert!(!marked(&app, 120, 30, "dim the picker"));
}

#[test]
fn palette_follows_the_mockups() {
    use ratatui::style::Color;
    let app = fixture();
    assert_eq!(style_of(&app, 120, 30, "koketang").fg, Some(Color::Yellow));
    let heading = style_of(&app, 120, 30, "consultation");
    assert_eq!(heading.fg, Some(Color::Cyan));
    assert!(
        heading
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD)
    );
    assert_eq!(
        style_of(&app, 120, 30, "squad clone").fg,
        Some(Color::Reset)
    );
    assert_eq!(style_of(&app, 120, 40, "!961").fg, Some(Color::Blue));
    let sel = style_of(&app, 120, 30, "◎ vet partner");
    assert_eq!((sel.fg, sel.bg), (Some(Color::Green), Some(Color::Reset)));
    assert!(marked(&app, 120, 30, "◎ vet partner"));
    assert_eq!(style_of(&app, 120, 30, "enter").fg, Some(Color::Blue));
    assert_eq!(style_of(&app, 120, 30, "attach").fg, Some(Color::Reset));
    assert_eq!(
        style_of(&app, 120, 30, "● confluence").fg,
        Some(Color::Green)
    );
}

#[test]
fn dashboard_palette_follows_the_mockups() {
    use ratatui::style::Color;
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    assert_eq!(style_of(&app, 160, 30, "NAME").fg, Some(Color::Reset));
    assert_eq!(
        style_of(&app, 160, 30, "squad clone").fg,
        Some(Color::Reset)
    );
    assert_eq!(style_of(&app, 160, 30, "consult-ds").fg, Some(Color::Reset));
    assert!(marked(&app, 160, 30, "vet partner"));
}

#[test]
fn home_draws_two_boxes() {
    let lines = render(&fixture(), 120, 30);
    assert!(lines[8].starts_with("┌ sessions [7] "), "{}", lines[8]);
    let right: Vec<usize> = lines[8]
        .chars()
        .enumerate()
        .filter(|(_, c)| *c == '┌')
        .map(|(i, _)| i)
        .collect();
    assert_eq!(right, [0, 37], "{}", lines[8]);
    assert!(lines[28].starts_with('└'), "{}", lines[28]);
}

#[test]
fn home_row_shows_cost() {
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    app.costs.insert(id, 1.8);
    let lines = render(&app, 120, 30);
    let row = lines.iter().find(|l| l.contains("◎ vet partner")).unwrap();
    let list: String = row.chars().take(36).collect();
    assert!(list.contains("$1.80"), "{list}");
    assert!(list.contains("3m"), "{list}");
}

#[test]
fn preview_title_carries_details() {
    let lines = render(&fixture(), 140, 30);
    assert!(
        lines[8].contains("preview   git  ─ vet partner ─"),
        "{}",
        lines[8]
    );
    assert!(!lines[8].contains("elim/vet-partner"), "{}", lines[8]);
}

#[test]
fn preview_area_is_inside_box() {
    assert_eq!(
        preview_area(Rect::new(0, 0, 120, 30)),
        Some(Rect::new(39, 9, 79, 19))
    );
    assert_eq!(preview_area(Rect::new(0, 0, 90, 30)), None);
}

fn global_only() -> App {
    let state = State {
        groups: vec![],
        projects: vec![],
        sessions: vec![
            sess("test", Group::Global, None),
            sess("notes", Group::Global, None),
        ],
    };
    let mut app = App::new(state, "/h".into(), "/h".into());
    app.screen = Screen::Sessions;
    app.sync_selection();
    app
}

fn header_of(lines: &[String]) -> String {
    lines
        .iter()
        .find(|l| l.contains("NAME") && l.contains("LAST"))
        .unwrap()
        .clone()
}

#[test]
fn dashboard_hides_empty_columns() {
    let lines = render(&global_only(), 160, 30);
    let header = header_of(&lines);
    for gone in ["BRANCH", "DIFF", "PR", "COST", "MODEL", "CTX"] {
        assert!(!header.contains(gone), "{header}");
    }
    for kept in ["NAME", "REPO", "AGE", "ACTIVE", "LAST"] {
        assert!(header.contains(kept), "{header}");
    }
}

#[test]
fn dashboard_shows_cost_column() {
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    let id = app.selected_session().unwrap().id;
    app.costs.insert(id, 1.8);
    let lines = render(&app, 160, 30);
    assert!(header_of(&lines).contains("COST"));
    let row = lines.iter().find(|l| l.contains("vet partner")).unwrap();
    assert!(row.contains("$1.80"), "{row}");
}

#[test]
fn last_falls_back_to_state() {
    let lines = render(&global_only(), 160, 30);
    let row = lines.iter().find(|l| l.contains("notes")).unwrap();
    assert!(
        row.trim_end()
            .trim_end_matches('│')
            .trim_end()
            .ends_with("idle"),
        "{row}"
    );
}

#[test]
fn totals_include_cost() {
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    app.costs.insert(ids[1], 1.8);
    app.costs.insert(ids[2], 0.5);
    let s = screen(&render(&app, 160, 30));
    assert!(s.contains("$2.30"), "{s}");
}

#[test]
fn help_lists_every_key_binding() {
    let mut app = fixture();
    app.dialog = Some(Dialog::Help);
    let s = screen(&render(&app, 120, 40));
    for b in crate::keys::BINDINGS {
        let row = format!("{}  {}", b.key, b.help);
        assert!(s.contains(&row), "{row}\n{s}");
    }
}

#[test]
fn help_has_sections() {
    let mut app = fixture();
    app.dialog = Some(Dialog::Help);
    let lines = render(&app, 120, 40);
    let s = screen(&lines);
    for section in ["Navigate", "Sessions", "Projects", "General"] {
        assert!(s.contains(section), "{s}");
    }
    assert!(!s.contains("Status"), "{s}");
    assert!(s.contains("alt-j k  move up or down"), "{s}");
    assert!(s.contains("press any key to close"), "{s}");
    assert!(s.contains("fold, or a session's git"), "{s}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Navigate") && l.contains("Projects")),
        "{s}"
    );
    let small = render(&app, 80, 24);
    let small_s = screen(&small);
    for line in [
        "Navigate",
        "Projects",
        "General",
        "ctrl-q",
        "Git view",
        "Killed",
        "x  delete forever",
        "fold, or a session's git",
        "ctrl-c",
    ] {
        assert!(small_s.contains(line), "{small_s}");
    }
    let narrow = screen(&render(&app, 60, 60));
    for section in ["Navigate", "Sessions", "Projects", "General"] {
        assert!(narrow.contains(section), "{narrow}");
    }
}

#[test]
fn picker_lists_matches() {
    let mut app = fixture();
    app.repos = vec!["/h/x/koketang".into(), "/h/notes".into()];
    app.dialog = Some(Dialog::AddProject {
        input: LineInput::new("kan"),
        selected: 0,
        group: None,
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("~/x/koketang"), "{s}");
    assert!(!s.contains("~/notes"), "{s}");
    assert!(marked(&app, 120, 30, "~/x/koketang"));
}

#[test]
fn picker_dims_added_projects() {
    let mut app = fixture();
    app.repos = vec!["/h/x/koketang".into(), "/r/org".into()];
    app.dialog = Some(Dialog::AddProject {
        input: LineInput::default(),
        selected: 0,
        group: None,
    });
    assert_eq!(style_of(&app, 120, 30, "/r/org").fg, crate::ui::dim().fg);
    assert_ne!(
        style_of(&app, 120, 30, "~/x/koketang").fg,
        crate::ui::dim().fg
    );
}

#[test]
fn picker_highlights_matches_on_the_selected_row() {
    let mut app = fixture();
    app.repos = vec!["/h/x/zebra".into()];
    app.dialog = Some(Dialog::AddProject {
        input: LineInput::new("zeb"),
        selected: 0,
        group: None,
    });
    assert!(marked(&app, 120, 30, "~/x/zebra"));
    assert_eq!(style_of(&app, 120, 30, "zebra").fg, crate::ui::key().fg);
}

#[test]
fn picker_keeps_the_end_of_long_paths() {
    let mut app = fixture();
    let deep = format!("/h/{}koketang-tail", "very-long-folder/".repeat(6));
    app.repos = vec![deep.into()];
    app.dialog = Some(Dialog::AddProject {
        input: LineInput::default(),
        selected: 0,
        group: None,
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("…"), "{s}");
    assert!(s.contains("koketang-tail"), "{s}");
}

#[test]
fn dialogs_have_side_padding() {
    let mut app = fixture();
    app.dialog = Some(Dialog::Rename {
        id: app.selected_session().unwrap().id,
        input: LineInput::new("vet partner"),
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("│  vet partner"), "{s}");
}

#[test]
fn header_shows_logo_counts_and_cost() {
    let mut app = fixture();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    app.costs.insert(ids[1], 1.25);
    let lines = render(&app, 160, 30);
    let header = screen(&lines[..6]);
    assert!(lines[0].starts_with("┌ koketang "), "{header}");
    assert!(lines[5].starts_with('└'), "{header}");
    assert!(header.contains(r"|_\_\ \___/"), "{header}");
    assert!(header.contains("▀████████████████▀  | / /"), "{header}");
    assert!(header.contains("sessions  7 in 4 projects"), "{header}");
    assert!(header.contains("◐ 2 running"), "{header}");
    assert!(header.contains("◎ 2 waiting"), "{header}");
    assert!(header.contains("○ 1 paused"), "{header}");
    assert!(header.contains("$1.25"), "{header}");
}

#[test]
fn header_fills_four_lines_with_limits_last() {
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    app.costs.insert(id, 1.25);
    let now = format::now();
    let mut u = usage(None, None, now);
    u.five_hour = Some(crate::usage::Limit {
        used_pct: 4,
        resets_at: now + 2 * 3600 + 60,
    });
    u.seven_day = Some(crate::usage::Limit {
        used_pct: 12,
        resets_at: now + 86_400,
    });
    app.usage.insert(id, u);
    app.filter = Some(LineInput::new("vet"));
    app.filter_editing = false;
    let lines = render(&app, 140, 30);
    assert!(
        lines[1].contains("sessions  7 in 4 projects   ◐ 2 running"),
        "{}",
        lines[1]
    );
    assert!(lines[1].contains("/vet"), "{}", lines[1]);
    assert!(lines[2].contains("cost      $1.25"), "{}", lines[2]);
    assert!(
        lines[3].contains(&format!(
            "session   5-hour  [▓░░░░░░░░░] 4%  (resets {})",
            format::clock(now + 2 * 3600 + 60)
        )),
        "{}",
        lines[3]
    );
    assert!(
        lines[4].contains(&format!(
            "│           weekly  [▓▓░░░░░░░░] 12% (resets {})",
            format::day_clock(now + 86_400)
        )),
        "{}",
        lines[4]
    );
}

#[test]
fn limit_bars_fill_by_tenths_and_share_the_limit_colour() {
    use ratatui::style::Color;
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    let now = format::now();
    let mut u = usage(None, None, now);
    u.five_hour = Some(crate::usage::Limit {
        used_pct: 0,
        resets_at: now + 3600,
    });
    u.seven_day = Some(crate::usage::Limit {
        used_pct: 85,
        resets_at: now + 86_400,
    });
    app.usage.insert(id, u);
    let header = screen(&render(&app, 160, 30)[..6]);
    assert!(
        header.contains("5-hour  [░░░░░░░░░░] 0%  (resets"),
        "{header}"
    );
    assert!(
        header.contains("weekly  [▓▓▓▓▓▓▓▓▓░] 85% (resets"),
        "{header}"
    );
    assert_eq!(style_of(&app, 160, 30, "▓▓▓▓▓▓▓▓▓░").fg, Some(Color::Red));
    assert_eq!(style_of(&app, 160, 30, "░░░░░░░░░░").fg, Some(Color::Green));
}

#[test]
fn short_terminal_keeps_a_one_line_top() {
    let lines = render(&fixture(), 120, 16);
    assert!(lines[0].starts_with(" koketang"), "{}", lines[0]);
    assert!(lines[0].contains("◎ 2 waiting"), "{}", lines[0]);
    assert!(lines[2].starts_with("┌ sessions"), "{}", lines[2]);
}

#[test]
fn crab_is_red() {
    use ratatui::style::Color;
    let claw = style_of(&fixture(), 160, 30, "▄▀▀▄          ▄▀▀▄");
    assert_eq!(
        (claw.fg, claw.bg),
        (Some(header::CRAB_RED), Some(Color::Reset))
    );
    let rim = style_of(&fixture(), 160, 30, "▀████████████████▀");
    assert_eq!(rim.fg, Some(Color::DarkGray));
}

#[test]
fn header_drops_the_icon_before_the_counts() {
    let lines = render(&fixture(), 140, 30);
    let header = screen(&lines[..6]);
    assert!(header.contains("○ 1 paused"), "{header}");
    assert!(!header.contains("▄▀▀▄"), "{header}");
    assert!(header.contains(r"|_\_\ \___/"), "{header}");
}

#[test]
fn help_section_labels_stand_out() {
    use ratatui::style::{Color, Modifier};
    let mut app = fixture();
    app.dialog = Some(Dialog::Help);
    for label in ["Navigate", "Projects", "General"] {
        let st = style_of(&app, 120, 40, label);
        assert_eq!(st.fg, Some(Color::Cyan), "{label}");
        assert!(st.add_modifier.contains(Modifier::BOLD), "{label}");
    }
}

#[test]
fn help_mentions_scrolling() {
    let mut app = fixture();
    app.dialog = Some(Dialog::Help);
    let s = screen(&render(&app, 120, 40));
    assert!(s.contains("shift-↑ ↓"), "{s}");
}

fn usage(model: Option<&str>, ctx: Option<u8>, at: i64) -> crate::usage::Usage {
    crate::usage::Usage {
        model: model.map(String::from),
        context_pct: ctx,
        five_hour: None,
        seven_day: None,
        at,
    }
}

#[test]
fn dashboard_shows_model_and_context() {
    use ratatui::style::Color;
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    app.usage
        .insert(ids[2], usage(Some("Opus 5.5"), Some(6), 0));
    app.usage
        .insert(ids[3], usage(Some("Sonnet 5.5"), Some(85), 0));
    let lines = render(&app, 180, 30);
    let header = header_of(&lines);
    assert!(
        header.contains("MODEL") && header.contains("CTX"),
        "{header}"
    );
    let row = lines
        .iter()
        .find(|l| l.contains("procedure flags"))
        .unwrap();
    assert!(row.contains("Sonnet 5.5") && row.contains("85%"), "{row}");
    assert_eq!(style_of(&app, 180, 30, "85%").fg, Some(WAITING));
    assert_ne!(style_of(&app, 180, 30, "Sonnet 5.5").fg, Some(Color::Reset));
}

#[test]
fn header_shows_the_latest_limits() {
    let mut app = fixture();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    let now = format::now();
    let mut old = usage(None, None, now - 100);
    old.five_hour = Some(crate::usage::Limit {
        used_pct: 1,
        resets_at: now,
    });
    let mut new = usage(None, None, now - 5);
    new.five_hour = Some(crate::usage::Limit {
        used_pct: 4,
        resets_at: now + 2 * 3600 + 60,
    });
    new.seven_day = Some(crate::usage::Limit {
        used_pct: 12,
        resets_at: now + 86_400,
    });
    app.usage.insert(ids[1], old);
    app.usage.insert(ids[2], new);
    let header = screen(&render(&app, 140, 30)[..6]);
    assert!(
        header.contains(&format!(
            "5-hour  [▓░░░░░░░░░] 4%  (resets {})",
            format::clock(now + 2 * 3600 + 60)
        )),
        "{header}"
    );
    assert!(
        header.contains("weekly  [▓▓░░░░░░░░] 12% (resets"),
        "{header}"
    );
}

#[test]
fn tab_strip_labels_and_highlights_the_current_tab() {
    use ratatui::style::Color;
    let mut app = fixture();
    let lines = render(&app, 120, 30);
    assert!(lines[6].contains("1 home"), "{}", lines[6]);
    assert!(lines[6].contains("3 sessions"), "{}", lines[6]);
    assert!(!lines[6].contains("switch"), "{}", lines[6]);
    let home = style_of(&app, 120, 30, "1 home");
    assert_eq!((home.fg, home.bg), (Some(Color::Reset), Some(Color::Reset)));
    assert!(
        home.add_modifier
            .contains(ratatui::style::Modifier::BOLD | ratatui::style::Modifier::REVERSED)
    );
    assert!(
        !home
            .add_modifier
            .contains(ratatui::style::Modifier::UNDERLINED)
    );
    assert_eq!(
        cell_after(&app, 120, 30, "3 sessions", 2).fg,
        Some(Color::Reset)
    );
    assert!(marked(&app, 120, 30, "◎ vet partner"));

    app.tabs_focused = true;
    let lines = render(&app, 120, 30);
    assert!(lines[6].contains("h l switch"), "{}", lines[6]);
    assert_eq!(style_of(&app, 120, 30, "1 home").bg, Some(Color::Cyan));
    assert_ne!(style_of(&app, 120, 30, "3 sessions").bg, Some(Color::Cyan));
    assert!(!marked(&app, 120, 30, "◎ vet partner"));

    app.screen = Screen::Sessions;
    app.sync_selection();
    assert_eq!(style_of(&app, 120, 30, "3 sessions").bg, Some(Color::Cyan));
    assert!(!marked(&app, 120, 30, "◎ vet partner"));
}

#[test]
fn short_terminal_keeps_the_tab_strip() {
    let lines = render(&fixture(), 120, 16);
    assert!(lines[1].contains("1 home"), "{}", lines[1]);
}

#[test]
fn the_cursor_row_has_no_cyan_background() {
    use ratatui::style::Color;
    let app = fixture();
    let mut t = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, &app, &labels)).unwrap();
    let buf = t.backend().buffer().clone();
    for y in 0..30 {
        for x in 0..120 {
            let c = &buf[(x, y)];
            assert_ne!(c.bg, Color::Cyan, "cyan background at {x},{y}");
        }
    }
}

#[test]
fn panel_titles_are_bold_cyan_with_yellow_counts() {
    use ratatui::style::{Color, Modifier};
    let mut app = fixture();
    for needle in ["sessions [7]", "vet partner ─"] {
        let st = style_of(&app, 120, 30, needle);
        assert_eq!(st.fg, Some(Color::Cyan), "{needle}");
        assert!(st.add_modifier.contains(Modifier::BOLD), "{needle}");
    }
    assert_eq!(style_of(&app, 120, 30, "[7]").fg, Some(Color::Yellow));
    let id = app.selected_session().unwrap().id;
    app.costs.insert(id, 1.8);
    app.dialog = Some(Dialog::Help);
    let help = style_of(&app, 120, 40, "┌ help ");
    assert_eq!(help.fg, Some(Color::Cyan));
    let pill = cell_after(&app, 120, 40, "┌ help ", 2);
    assert!(
        pill.add_modifier
            .contains(Modifier::BOLD | Modifier::REVERSED)
    );
}

#[test]
fn labels_are_bold_yellow() {
    use ratatui::style::{Color, Modifier};
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    app.costs.insert(id, 1.8);
    for needle in ["project  consultation", "branch   elim", "cost      $"] {
        let st = style_of(&app, 120, 40, needle);
        assert_eq!(st.fg, Some(Color::Yellow), "{needle}");
        assert!(st.add_modifier.contains(Modifier::BOLD), "{needle}");
    }
    assert_eq!(
        style_of(&app, 120, 40, "elim/vet-partner").fg,
        Some(Color::Cyan)
    );
}

#[test]
fn limits_are_coloured_by_how_close_they_are() {
    use ratatui::style::Color;
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    let now = format::now();
    let mut u = usage(None, None, now);
    u.five_hour = Some(crate::usage::Limit {
        used_pct: 14,
        resets_at: now + 3600,
    });
    u.seven_day = Some(crate::usage::Limit {
        used_pct: 63,
        resets_at: now + 86_400,
    });
    app.usage.insert(id, u.clone());
    assert_eq!(style_of(&app, 140, 30, "14%").fg, Some(Color::Green));
    assert_eq!(style_of(&app, 140, 30, "63%").fg, Some(Color::Yellow));
    u.seven_day = Some(crate::usage::Limit {
        used_pct: 91,
        resets_at: now + 86_400,
    });
    app.usage.insert(id, u);
    assert_eq!(style_of(&app, 140, 30, "91%").fg, Some(Color::Red));
}

#[test]
fn session_ages_use_the_default_colour() {
    use ratatui::style::{Color, Modifier};
    let app = fixture();
    let lines = render(&app, 120, 30);
    let (y, row) = lines
        .iter()
        .enumerate()
        .find(|(_, l)| l.contains("vet radar dive"))
        .unwrap();
    let byte = row.rfind("1d").unwrap();
    let col = row[..byte].chars().count() as u16;
    let mut t = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, &app, &labels)).unwrap();
    let st = t.backend().buffer()[(col, y as u16)].style();
    assert!(!st.add_modifier.contains(Modifier::DIM));
    assert_eq!(st.fg, Some(Color::Reset));
}

fn animated(frame: u64) -> App {
    let mut app = fixture();
    app.animations = true;
    app.frame = frame;
    app
}

fn red_cells(app: &App, w: u16) -> usize {
    let mut t = Terminal::new(TestBackend::new(w, 30)).unwrap();
    let labels = app.labels();
    t.draw(|f| draw(f, app, &labels)).unwrap();
    let buf = t.backend().buffer().clone();
    (0..6)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let c = &buf[(x, y)];
            c.fg == header::CRAB_RED || c.bg == header::CRAB_RED
        })
        .count()
}

fn icon_rows(app: &App) -> String {
    screen(&render(app, 160, 30)[1..5])
}

#[test]
fn running_sessions_spin() {
    let a = screen(&render(&animated(INTRO_FRAMES), 120, 30));
    let b = screen(&render(&animated(INTRO_FRAMES + 2), 120, 30));
    assert!(a.contains("◓ squad clone"), "{a}");
    assert!(b.contains("◑ squad clone"), "{b}");
    assert!(!a.contains("● squad clone"));
    let still = screen(&render(&fixture(), 120, 30));
    assert!(still.contains("◐ squad clone"), "{still}");
}

#[test]
fn starting_sessions_spin() {
    let mut app = animated(INTRO_FRAMES);
    let id = app.state.sessions[4].id;
    app.creating.insert(id);
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("◓ vet radar dive"), "{s}");
    assert_eq!(
        style_of(&app, 120, 30, "◓ vet radar dive").fg,
        Some(ratatui::style::Color::Green)
    );
}

#[test]
fn waiting_sessions_pulse() {
    use ratatui::style::Modifier;
    let on = style_of(&animated(INTRO_FRAMES), 120, 30, "◎ wording");
    let off = style_of(&animated(INTRO_FRAMES + 4), 120, 30, "◎ wording");
    assert_ne!(
        on.add_modifier.contains(Modifier::BOLD),
        off.add_modifier.contains(Modifier::BOLD)
    );
}

#[test]
fn header_shows_the_wordmark() {
    let lines = render(&fixture(), 160, 30);
    assert!(
        lines[3].contains(r"| / / / _ \ | / / / -_)"),
        "{}",
        lines[3]
    );
    assert!(
        lines[4].contains(r"|_\_\ \___/ |_\_\ \___|"),
        "{}",
        lines[4]
    );
    assert!(lines[5].starts_with('└'), "{}", lines[5]);
    assert!(lines[5].contains("─|___/─"), "{}", lines[5]);
}

#[test]
fn mascot_rises_out_of_the_pot_on_load() {
    assert_eq!(red_cells(&animated(0), 160), 0);
    let mid = red_cells(&animated(INTRO_FRAMES / 2), 160);
    let done = red_cells(&animated(INTRO_FRAMES), 160);
    assert!(mid > 0 && mid < done, "{mid} {done}");
}

#[test]
fn mascot_bubbles_while_running_and_snaps_while_waiting() {
    let mut running = animated(INTRO_FRAMES);
    let ids: Vec<Uuid> = running.state.sessions.iter().map(|s| s.id).collect();
    running.statuses.remove(&ids[2]);
    running.statuses.remove(&ids[5]);
    let frames: Vec<String> = (0..8)
        .map(|i| {
            running.frame = INTRO_FRAMES + i;
            icon_rows(&running)
        })
        .collect();
    assert!(
        frames.windows(2).any(|w| w[0] != w[1]),
        "bubbles never move"
    );
    assert!(frames.iter().any(|f| f.contains('▀') || f.contains('▄')));

    let waiting = |i| icon_rows(&animated(INTRO_FRAMES + i));
    assert_ne!(waiting(0), waiting(4), "claws never snap");
}

#[test]
fn mascot_is_still_when_idle_or_animations_are_off() {
    let mut idle = animated(INTRO_FRAMES);
    idle.statuses.clear();
    for s in &mut idle.state.sessions {
        s.paused = true;
    }
    let a = icon_rows(&idle);
    idle.frame += 5;
    assert_eq!(a, icon_rows(&idle));
    let off = fixture();
    assert_eq!(icon_rows(&off), {
        let mut f = fixture();
        f.frame = 3;
        icon_rows(&f)
    });
    assert!(red_cells(&off, 160) > 0);
}

#[test]
fn picker_says_scanning_until_repos_arrive() {
    let mut app = animated(INTRO_FRAMES);
    app.scanning = true;
    app.dialog = Some(Dialog::AddProject {
        input: LineInput::default(),
        selected: 0,
        group: None,
    });
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("◓ scanning…"), "{s}");
    app.scanning = false;
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("no matching repos"), "{s}");
}

fn with_git_view() -> App {
    use crate::git::{Change, Commit, GitStatus, Item};
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    let c = |h: &str, ahead| Commit {
        hash: h.into(),
        subject: format!("subject {h}"),
        ahead,
    };
    app.git_status.insert(
        id,
        GitStatus {
            branch: "elim/vet-partner".into(),
            base: "origin/main".into(),
            ahead: 1,
            untracked: vec![],
            changes: vec![Change {
                code: "M".into(),
                path: "README".into(),
            }],
            commits: vec![c("a1", true), c("b1", false)],
        },
    );
    app.git = Some(crate::git_view::GitView::new(id));
    app.git_loaded(id);
    app.git_detail = Some((
        Item::Commit("a1".into()),
        "commit a1\nAuthor: someone\n\n+added line\n".into(),
    ));
    app
}

#[test]
fn git_view_renders_in_the_preview_pane() {
    let app = with_git_view();
    let s = screen(&render(&app, 140, 40));
    for want in [
        "preview   git",
        "Head:",
        "elim/vet-partner",
        "Base:",
        "1 ahead",
        "▾ Changes (1)",
        "M README",
        "a1 subject a1",
        "── origin/main ──",
        "Author: someone",
        "+added line",
        "tab fold",
        "h back",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    assert!(marked(&app, 140, 40, "a1 subject a1"));
    assert!(!marked(&app, 140, 40, "vet partner"));
}

#[test]
fn git_detail_scrolls() {
    let mut app = with_git_view();
    app.git.as_mut().unwrap().scroll = 1;
    let s = screen(&render(&app, 140, 40));
    assert!(!s.contains("commit a1"), "{s}");
    assert!(s.contains("Author: someone"), "{s}");
}

#[test]
fn filter_line_hints_ctrl_j_and_k() {
    let mut app = fixture();
    app.filter = Some(LineInput::new("vet"));
    app.filter_editing = true;
    let lines = render(&app, 120, 30);
    assert!(lines[29].contains("/vet"), "{}", lines[29]);
    assert!(lines[29].contains("ctrl-j k move"), "{}", lines[29]);
}

#[test]
fn list_width_scales_with_the_window() {
    let col = |w: u16| {
        let lines = render(&fixture(), w, 30);
        lines[8]
            .chars()
            .enumerate()
            .filter(|(_, c)| *c == '┌')
            .map(|(i, _)| i)
            .nth(1)
    };
    assert_eq!(col(120), Some(37));
    assert_eq!(col(160), Some(49));
    assert_eq!(col(220), Some(51));
    assert_eq!(
        preview_area(Rect::new(0, 0, 160, 30)).map(|r| r.x),
        Some(51)
    );
}

#[test]
fn groups_are_separated_by_a_blank_line() {
    let lines = render(&fixture(), 120, 30);
    let list = |l: &String| l.chars().skip(1).take(34).collect::<String>();
    let heading = lines
        .iter()
        .position(|l| list(l).contains("▾ consultation"))
        .unwrap();
    assert_eq!(
        list(&lines[heading - 1]).trim(),
        "",
        "{}",
        lines[heading - 1]
    );
    let first = lines
        .iter()
        .position(|l| list(l).contains("▾ global"))
        .unwrap();
    assert_eq!(first, 9, "no gap above the first group");
}

#[test]
fn collapsed_and_empty_projects_stack_without_gaps() {
    let mut app = fixture();
    app.collapsed.insert(proj("/r/consultation"));
    let lines = render(&app, 120, 40);
    let list = |l: &String| l.chars().skip(1).take(34).collect::<String>();
    let at = lines
        .iter()
        .position(|l| list(l).contains("▸ consultation"))
        .unwrap();
    assert!(list(&lines[at + 1]).contains("▾ "), "{}", lines[at + 1]);
    let bottom = lines
        .iter()
        .skip(at)
        .position(|l| l.starts_with('└'))
        .map(|i| i + at)
        .unwrap();
    assert!(
        !list(&lines[bottom - 1]).trim().is_empty(),
        "list box should end right after the last row: {}",
        lines[bottom - 1]
    );
}

#[test]
fn selection_stays_visible_with_group_gaps() {
    let mut app = fixture();
    let last = app
        .state
        .sessions
        .iter()
        .find(|s| s.name == "ezyvet-deepdive")
        .unwrap()
        .id;
    app.selection = Some(crate::app::Selection::Session(last));
    app.sync_selection();
    let s = screen(&render(&app, 120, 16));
    assert!(s.contains("○ ezyvet-deepdive"), "{s}");
}

#[test]
fn costs_are_dimmed_like_metadata() {
    use ratatui::style::Color;
    let mut app = fixture();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    app.costs.insert(ids[1], 4.2);
    app.costs.insert(ids[3], 1.0);
    assert_eq!(style_of(&app, 120, 30, "$4.20").fg, Some(Color::DarkGray));
    assert_ne!(style_of(&app, 120, 30, "$5.20").fg, Some(Color::DarkGray));
    app.screen = Screen::Sessions;
    app.sync_selection();
    assert_eq!(style_of(&app, 160, 30, "$4.20  ").fg, Some(Color::DarkGray));
}

#[test]
fn commit_hashes_are_yellow() {
    use ratatui::style::{Color, Modifier};
    let app = with_git_view();
    let st = style_of(&app, 140, 40, "b1 subject b1");
    assert_eq!(st.fg, Some(Color::Yellow));
    assert!(!st.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn git_detail_draws_a_rule_between_message_and_diff() {
    use crate::git::Item;
    let mut app = with_git_view();
    app.git_detail = Some((
		Item::Commit("a1".into()),
		"commit a1\n\n    the message\n---\n README | 1 +\n\ndiff --git a/README b/README\n--- a/README\n+++ b/README\n".into(),
	));
    let lines = render(&app, 140, 40);
    let at = lines
        .iter()
        .position(|l| l.contains("the message"))
        .unwrap();
    let rule = lines[at + 1..]
        .iter()
        .find(|l| l.contains("──────────"))
        .expect("a rule after the message");
    assert!(!rule.contains("---"), "{rule}");
    assert!(!lines.iter().any(|l| l.trim_matches(['│', ' ']) == "---"));
    assert!(lines.iter().any(|l| l.contains("--- a/README")));
}

#[test]
fn preview_and_git_tabs_match_the_top_tabs() {
    use ratatui::style::{Color, Modifier};
    let open = with_git_view();
    let preview = style_of(&open, 140, 40, "preview");
    assert_eq!(preview.fg, Some(Color::Reset));
    assert!(!preview.add_modifier.contains(Modifier::REVERSED));
    let closed = fixture();
    let preview = style_of(&closed, 140, 40, "preview");
    assert!(
        preview
            .add_modifier
            .contains(Modifier::REVERSED | Modifier::BOLD)
    );
    assert!(!preview.add_modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn git_view_keeps_head_and_base_in_view() {
    use crate::git::Commit;
    let mut app = with_git_view();
    let id = app.git.as_ref().unwrap().id;
    let status = app.git_status.get_mut(&id).unwrap();
    status.commits = (0..60)
        .map(|i| Commit {
            hash: format!("h{i:02}"),
            subject: format!("subject {i}"),
            ahead: i < 3,
        })
        .collect();
    let last = app.git_rows().len() - 1;
    app.git.as_mut().unwrap().cursor = last;
    let s = screen(&render(&app, 140, 40));
    assert!(s.contains("Head:"), "{s}");
    assert!(s.contains("Base:"), "{s}");
    assert!(s.contains("h59 subject 59"), "{s}");
}

#[test]
fn dashboard_strip_leaves_counts_and_cost_to_the_header() {
    let mut app = fixture();
    app.screen = Screen::Sessions;
    app.sync_selection();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    app.costs.insert(ids[1], 2.0);
    let lines = render(&app, 160, 30);
    let strip = &lines[9];
    assert!(strip.contains("+214 −37"), "{strip}");
    assert!(strip.contains("1 PR"), "{strip}");
    assert!(!strip.contains("running"), "{strip}");
    assert!(!strip.contains("$2.00"), "{strip}");
}

#[test]
fn idle_is_filled_and_paused_is_empty() {
    use ratatui::style::Color;
    let app = fixture();
    let s = screen(&render(&app, 120, 30));
    assert!(s.contains("● confluence"), "{s}");
    assert!(s.contains("○ ezyvet-deepdive"), "{s}");
    assert_eq!(style_of(&app, 120, 30, "○ ezyvet").fg, Some(Color::Green));
    assert_eq!(
        style_of(&app, 120, 30, "● confluence").fg,
        Some(Color::Green)
    );
}

#[test]
fn every_status_glyph_is_green() {
    use ratatui::style::Color;
    let app = fixture();
    for needle in ["● confluence", "◎ wording", "◐ squad clone", "○ ezyvet"] {
        assert_eq!(
            style_of(&app, 120, 30, needle).fg,
            Some(Color::Green),
            "{needle}"
        );
    }
}

fn corners(line: &str) -> Vec<usize> {
    line.chars()
        .enumerate()
        .filter(|(_, c)| *c == '┌')
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn panels_have_a_one_column_gutter_and_tabs_have_room() {
    let lines = render(&fixture(), 120, 40);
    assert!(lines[6].contains("1 home"), "{}", lines[6]);
    assert_eq!(lines[7].trim(), "", "{}", lines[7]);
    assert_eq!(corners(&lines[8]), [0, 37], "{}", lines[8]);
    assert_eq!(
        preview_area(Rect::new(0, 0, 120, 40)),
        Some(Rect::new(39, 9, 79, 29))
    );
}

#[test]
fn session_list_fits_its_rows_and_details_fill_the_rest() {
    let lines = render(&fixture(), 120, 40);
    let left = |l: &String| l.chars().take(36).collect::<String>();
    let bottom = lines
        .iter()
        .skip(9)
        .position(|l| left(l).starts_with('└'))
        .map(|i| i + 9)
        .unwrap();
    assert!(bottom < 30, "list box should end early, ended at {bottom}");
    assert!(
        left(&lines[bottom + 1]).starts_with("┌ vet partner "),
        "{}",
        lines[bottom + 1]
    );
    let details: String = lines[bottom + 1..39]
        .iter()
        .map(left)
        .collect::<Vec<_>>()
        .join("\n");
    for want in [
        "project",
        "consultation",
        "branch",
        "elim/vet-partner",
        "diff",
        "+214 −37",
        "!961",
        "age",
        "last",
        "needs permission",
    ] {
        assert!(details.contains(want), "{want}\n{details}");
    }
}

#[test]
fn details_follow_the_selection_and_show_cost_and_model() {
    let mut app = fixture();
    let id = app.selected_session().unwrap().id;
    app.costs.insert(id, 1.8);
    app.usage.insert(id, usage(Some("Opus 5.5"), Some(6), 0));
    let s = screen(&render(&app, 120, 40));
    assert!(s.contains("Opus 5.5 · 6% ctx"), "{s}");
    assert!(s.contains("cost     $1.80"), "{s}");
    let mut heading = fixture();
    heading.selection = Some(crate::app::Selection::Heading(proj("/r/consultation")));
    heading.sync_selection();
    let s = screen(&render(&heading, 120, 40));
    assert!(s.contains("┌ consultation "), "{s}");
}

#[test]
fn preview_bottom_border_is_plain_again() {
    let lines = render(&fixture(), 120, 40);
    let last = lines.iter().rposition(|l| l.contains('┘')).unwrap();
    assert!(!lines[last].contains("elim/vet-partner"), "{}", lines[last]);
}

fn dashboard() -> App {
    let mut app = fixture();
    app.screen = Screen::Dashboard;
    app
}

fn with_snapshot(app: &mut App) {
    use crate::overview::{Segment, Snapshot};
    let now = format::now();
    let today = jiff::Timestamp::from_second(now)
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::system())
        .date();
    let spend = (0..14)
        .rev()
        .map(|n| {
            let d = today.checked_sub(jiff::Span::new().days(n)).unwrap();
            (d, if n == 0 { 6.0 } else { 1.0 })
        })
        .collect();
    let vet = app.state.sessions[2].id.to_string();
    let mut lanes = std::collections::HashMap::new();
    lanes.insert(
        vet,
        vec![Segment {
            from: now - 3 * 3600,
            to: now,
            activity: Activity::Running,
        }],
    );
    app.overview = Some(Snapshot {
        since: Some(now - 20 * 86_400),
        spend,
        weekly: vec![(now - 7200, 40.0), (now, 52.0)],
        week: Some(crate::usage::Limit {
            used_pct: 52,
            resets_at: now + 3 * 86_400,
        }),
        five: Some(crate::usage::Limit {
            used_pct: 34,
            resets_at: now + 3600,
        }),
        runs_out: Some(now + 86_400),
        lanes,
        month: Default::default(),
    });
}

#[test]
fn dashboard_is_tab_two_with_a_status_strip() {
    let app = dashboard();
    let lines = render(&app, 150, 40);
    let s = screen(&lines);
    assert!(
        lines[6].contains("1 home   2 dashboard   3 sessions"),
        "{}",
        lines[6]
    );
    assert!(
        s.contains("◎ 2 waiting  longest wording followup 20m"),
        "{s}"
    );
    assert!(s.contains("◐ 2 running"), "{s}");
    assert!(s.contains("enter attach the longest waiting"), "{s}");
}

#[test]
fn dashboard_panels_wait_for_the_log() {
    let mut app = dashboard();
    let s = screen(&render(&app, 150, 40));
    for title in [
        "weekly limit",
        "spend in koketang, last 14 days",
        "cost by project",
        "activity, last 3h",
        "context",
    ] {
        assert!(s.contains(title), "{title}\n{s}");
    }
    assert!(s.contains("loading…"), "{s}");
    app.overview = Some(Default::default());
    let s = screen(&render(&app, 150, 40));
    assert!(s.contains("no data yet"), "{s}");
    app.metrics_on = false;
    let s = screen(&render(&app, 150, 40));
    assert!(s.contains("metrics are off in config.toml"), "{s}");
}

#[test]
fn dashboard_draws_every_panel_from_a_snapshot() {
    use ratatui::style::Color;
    let mut app = dashboard();
    let ids: Vec<Uuid> = app.state.sessions.iter().map(|s| s.id).collect();
    app.costs.insert(ids[1], 4.0);
    app.costs.insert(ids[5], 1.0);
    app.usage.insert(ids[2], usage(Some("Opus"), Some(91), 0));
    app.usage.insert(ids[3], usage(Some("Opus"), Some(30), 0));
    with_snapshot(&mut app);
    let lines = render(&app, 150, 40);
    let s = screen(&lines);
    assert!(s.contains("weekly 52%"), "{s}");
    assert!(s.contains("runs out"), "{s}");
    assert!(s.contains("5-hour 34%"), "{s}");
    assert!(s.contains("$19.00 total · $1.36/day"), "{s}");
    let consult = lines
        .iter()
        .position(|l| l.contains("consultation  "))
        .unwrap();
    let ds = lines
        .iter()
        .position(|l| l.contains("consult-ds  "))
        .unwrap();
    assert!(consult < ds, "{s}");
    assert!(lines[consult].contains("$4.00"), "{}", lines[consult]);
    let vet = lines
        .iter()
        .position(|l| l.contains("vet part") && l.contains('['))
        .unwrap();
    let proc = lines
        .iter()
        .position(|l| l.contains("procedure") && l.contains('['))
        .unwrap();
    assert!(vet < proc, "{s}");
    assert!(lines[vet].contains("91%"), "{}", lines[vet]);
    assert_eq!(style_of(&app, 150, 40, "91%").fg, Some(Color::Red));
    let lane = lines
        .iter()
        .find(|l| l.contains("vet partner") && l.contains('▓'))
        .unwrap();
    assert!(lane.matches('▓').count() > 20, "{lane}");
    assert_eq!(style_of(&app, 150, 40, "▓▓▓").fg, Some(Color::Green));
}

#[test]
fn dashboard_stacks_and_survives_small_terminals() {
    let mut app = dashboard();
    with_snapshot(&mut app);
    let s = screen(&render(&app, 70, 60));
    assert!(s.contains("weekly limit"), "{s}");
    assert!(s.contains("context"), "{s}");
    for (w, h) in [(1, 1), (20, 8), (60, 14), (100, 20), (200, 60)] {
        render(&app, w, h);
    }
}

#[test]
fn the_weekly_chart_shows_a_lone_reading_and_no_flat_projection() {
    let mut app = dashboard();
    with_snapshot(&mut app);
    let braille = |app: &App| {
        let lines = render(app, 150, 40);
        let top = lines
            .iter()
            .position(|l| l.contains("weekly limit"))
            .unwrap();
        let end = lines
            .iter()
            .position(|l| l.contains("activity, last 3h"))
            .unwrap();
        lines[top..end]
            .iter()
            .flat_map(|l| l.chars().take(75))
            .filter(|c| ('\u{2801}'..='\u{28ff}').contains(c))
            .count()
    };
    let snap = app.overview.as_mut().unwrap();
    snap.weekly = vec![(format::now(), 20.0)];
    snap.runs_out = None;
    let lone = braille(&app);
    assert!((1..=2).contains(&lone), "{lone}");
    let lines = render(&app, 150, 40);
    let axis = lines
        .iter()
        .rposition(|l| l.matches(':').count() >= 3)
        .unwrap();
    assert!(lines[axis + 1].starts_with('└'), "{}", screen(&lines));
    let tall = render(&app, 150, 90);
    let top = tall
        .iter()
        .position(|l| l.contains("weekly limit"))
        .unwrap();
    let below = tall
        .iter()
        .position(|l| l.contains("activity, last 3h"))
        .unwrap();
    assert_eq!(below - top, 18, "{}", screen(&tall));
}

#[test]
fn a_pie_shows_how_the_last_three_hours_were_spent() {
    use ratatui::style::Color;
    let mut app = dashboard();
    with_snapshot(&mut app);
    let lines = render(&app, 150, 40);
    let s = screen(&lines);
    assert!(s.contains("time, last 3h"), "{s}");
    let legend = |word: &str| {
        lines
            .iter()
            .find(|l| l.contains(&format!("{word} ")) && l.contains('%') && l.contains('■'))
            .unwrap_or_else(|| panic!("{word}\n{s}"))
            .clone()
    };
    for word in ["running", "waiting", "idle"] {
        legend(word);
    }
    assert_eq!(style_of(&app, 150, 40, "■ running").fg, Some(Color::Green));
    let top = lines
        .iter()
        .position(|l| l.contains("time, last 3h"))
        .unwrap();
    let dots: usize = lines[top..]
        .iter()
        .map(|l| {
            l.chars()
                .filter(|c| ('\u{2801}'..='\u{28ff}').contains(c))
                .count()
        })
        .sum();
    assert!(dots > 20, "{s}");
}

#[test]
fn the_month_panel_tracks_spend_against_the_budget() {
    let mut app = dashboard();
    with_snapshot(&mut app);
    app.overview.as_mut().unwrap().month = crate::overview::Month {
        today: 4,
        days_in_month: 31,
        spent: 412.0,
        cumulative: vec![(1, 100.0), (2, 200.0), (3, 300.0), (4, 412.0)],
        projected: 3193.0,
        last_month_by_today: Some(350.0),
        last_month: Some(2400.0),
    };
    app.budget = Some(1000.0);
    let s = screen(&render(&app, 180, 44));
    for want in [
        "this month in koketang",
        "$412 spent · $588 left of $1,000",
        "41%",
        "on pace for $3,193 by the 31st, over budget",
        "last month by the 4th $350, up 18%",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    app.budget = None;
    app.overview.as_mut().unwrap().month.last_month_by_today = None;
    let s = screen(&render(&app, 180, 44));
    assert!(s.contains("$412 spent this month"), "{s}");
    assert!(s.contains("set monthly_budget in config.toml"), "{s}");
    assert!(s.contains("on pace for $3,193 by the 31st"), "{s}");
    assert!(!s.contains("over budget"), "{s}");
    assert!(!s.contains("last month"), "{s}");
}

#[test]
fn grouped_projects_are_indented_under_their_group() {
    let mut app = fixture();
    app.state.add_group("work", None).unwrap();
    app.state
        .set_group(std::path::Path::new("/r/consult-ds"), Some("work".into()));
    let s = screen(&render(&app, 120, 40));
    assert!(s.contains("▾ work/"), "{s}");
    assert!(s.contains("   ▾ consult-ds"), "{s}");
    assert!(s.contains("     ◎ wording follo"), "{s}");
    app.folded_groups.insert("work".into());
    let s = screen(&render(&app, 120, 40));
    assert!(s.contains("▸ work/  1 project"), "{s}");
    assert!(!s.contains("wording followup"), "{s}");
}

#[test]
fn todos_show_as_a_badge_and_in_the_right_pane() {
    let mut app = fixture();
    let c = Group::Project(PathBuf::from("/r/consultation"));
    app.todos = vec![
        crate::todo::Todo::new(
            "retry the poller\nit races kill-server",
            c.clone(),
            Some("vet partner".into()),
            0,
        ),
        crate::todo::Todo::new("dim the picker", c, None, 0),
    ];
    let s = screen(&render(&app, 140, 40));
    assert!(s.contains("consultation") && s.contains("✎ 2"), "{s}");
    app.selection = Some(crate::app::Selection::Heading(proj("/r/consultation")));
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('l'),
        crossterm::event::KeyModifiers::NONE,
    ));
    let s = screen(&render(&app, 140, 40));
    for needle in [
        "todos",
        "Open (2)",
        "□ retry the poller",
        "□ dim the picker",
        "it races kill-server",
        "from vet partner",
        "enter start or attach",
    ] {
        assert!(s.contains(needle), "{needle}\n{s}");
    }
}

#[test]
fn todo_view_takes_the_body_when_there_is_no_preview() {
    let mut app = fixture();
    app.todos = vec![crate::todo::Todo::new(
        "dim the picker",
        Group::Project(PathBuf::from("/r/consultation")),
        None,
        0,
    )];
    app.selection = Some(crate::app::Selection::Heading(proj("/r/consultation")));
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('l'),
        crossterm::event::KeyModifiers::NONE,
    ));
    let s = screen(&render(&app, 80, 30));
    assert!(s.contains("□ dim the picker"), "{s}");
}

#[test]
fn todo_detail_repeats_the_title_only_when_the_row_cannot_show_it_all() {
    let mut app = fixture();
    let c = Group::Project(PathBuf::from("/r/consultation"));
    app.todos = vec![crate::todo::Todo::new("dim the picker", c.clone(), None, 0)];
    app.selection = Some(crate::app::Selection::Heading(proj("/r/consultation")));
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('l'),
        crossterm::event::KeyModifiers::NONE,
    ));
    let s = screen(&render(&app, 140, 40));
    assert_eq!(s.matches("dim the picker").count(), 1, "{s}");

    let long = "retry list-sessions whenever the poller races a kill-server and loses the socket";
    app.todos = vec![crate::todo::Todo::new(long, c, None, 0)];
    let s = screen(&render(&app, 100, 40));
    assert!(s.contains("loses the socket"), "{s}");
}

#[test]
fn todo_dialog_shows_every_line_and_the_draft_keys() {
    let mut app = fixture();
    app.dialog = Some(Dialog::Todo {
        target: crate::app::TodoTarget::New {
            group: Group::Project(PathBuf::from("/r/consultation")),
        },
        input: LineInput::new("first line\nsecond line"),
    });
    let s = screen(&render(&app, 120, 30));
    for needle in [
        "new todo",
        "first line",
        "second line",
        "ctrl-j newline",
        "ctrl-g editor",
        "esc cancel",
    ] {
        assert!(s.contains(needle), "{needle}\n{s}");
    }
    app.dialog = Some(Dialog::Todo {
        target: crate::app::TodoTarget::Edit(Uuid::new_v4()),
        input: LineInput::default(),
    });
    let s = screen(&render(&app, 120, 30));
    assert!(
        s.contains("edit todo") && s.contains("what did you notice?"),
        "{s}"
    );
}

#[test]
fn palette_round_trips_through_a_tmux_option() {
    let p = crate::ui::Palette::new((250, 250, 250), (30, 30, 30));
    assert_eq!(p.encode(), "fafafa 1e1e1e");
    assert_eq!(crate::ui::Palette::decode("fafafa 1e1e1e\n"), Some(p));
    assert_eq!(crate::ui::Palette::decode(""), None);
    assert_eq!(crate::ui::Palette::decode("fafafa 1e1e"), None);
}

#[test]
fn the_pot_lightens_on_dark_backgrounds_and_follows_the_theme_when_unknown() {
    let rgb = Color::Rgb;
    assert_eq!(
        header::pot(Some(true)),
        (rgb(0x5c, 0x5c, 0x5c), rgb(0x3d, 0x3d, 0x3d))
    );
    assert_eq!(
        header::pot(Some(false)),
        (rgb(0x8a, 0x8a, 0x8a), rgb(0x4c, 0x4c, 0x4c))
    );
    assert_eq!(header::pot(None), (Color::DarkGray, Color::DarkGray));
}
