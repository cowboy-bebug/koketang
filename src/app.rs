use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use uuid::Uuid;

use crate::config::expand_tilde;
use crate::format::now;
use crate::git_view::{self, GitRow, GitView};
use crate::input::{LineInput, complete_path};
use crate::keys::{self, Action};
use crate::lifecycle::KillPlan;
use crate::picker;
use crate::todo::{self, Stage, Todo};

pub const PICKER_ROWS: usize = 8;
pub const NO_GROUP: &str = "no group";
pub const INTRO_FRAMES: u64 = 10;
const RESTART_CONFIRM_SECS: i64 = 5;
const CONVO_JUMP: usize = 10;
const TODO_NAME_MAX: usize = 40;
use crate::dash::{self, Col, Sort};
use crate::rows::{self, Row};
use crate::state::{Group, Session, State};
use crate::status::Status;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Dashboard,
    Sessions,
}

pub const TABS: [(Screen, &str); 3] = [
    (Screen::Home, "home"),
    (Screen::Dashboard, "dashboard"),
    (Screen::Sessions, "sessions"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Live,
    Killed,
}

pub const VIEWS: [(View, &str); 2] = [(View::Live, "live"), (View::Killed, "killed")];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    Session(Uuid),
    Heading(Group),
    ProjectGroup(String),
    Killed(Uuid),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TodoTarget {
    New { group: Group },
    Edit(Uuid),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TodoView {
    pub group: Group,
    pub cursor: usize,
    pub scroll: u16,
    pub folded: HashSet<Stage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodoRow {
    Heading(Stage, usize),
    Item(Uuid),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
    NewSession {
        group: Group,
        input: LineInput,
        in_place: bool,
        todo: Option<Uuid>,
    },
    Todo {
        target: TodoTarget,
        input: LineInput,
    },
    DeleteTodo(Uuid),
    AddProject {
        input: LineInput,
        selected: usize,
        group: Option<String>,
    },
    Rename {
        id: Uuid,
        input: LineInput,
    },
    NewGroup {
        after: Option<String>,
        input: LineInput,
    },
    RenameGroup {
        name: String,
        input: LineInput,
    },
    MoveProject {
        path: PathBuf,
        input: LineInput,
        selected: usize,
    },
    ConfirmKill {
        id: Uuid,
        plan: KillPlan,
    },
    DeleteRecord {
        id: Uuid,
        input: LineInput,
    },
    Help,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Attach(Uuid),
    Shell(Uuid),
    Diff(Uuid),
    Create {
        group: Group,
        name: String,
        in_place: bool,
        todo: Option<Uuid>,
    },
    Todo(todo::Op),
    TodoEditor(TodoTarget, String),
    AddProject(PathBuf, Option<String>),
    ScanRepos,
    LoadGit(Uuid),
    GitDetail(Uuid, crate::git::Item),
    GitPager(Uuid, crate::git::Item),
    LoadTranscript(Uuid, Vec<String>),
    PrepareKill(Uuid),
    Kill(Uuid),
    DeleteRecord(Uuid),
    Pause(Uuid),
    Resume(Uuid),
    Restart(Uuid),
    Save,
    Quit,
}

pub struct PickerMatch {
    pub path: String,
    pub added: bool,
}

pub struct App {
    pub state: State,
    pub statuses: HashMap<Uuid, Status>,
    pub costs: HashMap<Uuid, f64>,
    pub spent: f64,
    pub usage: HashMap<Uuid, crate::usage::Usage>,
    pub repos: Vec<PathBuf>,
    pub git: Option<GitView>,
    pub git_status: HashMap<Uuid, crate::git::GitStatus>,
    pub git_detail: Option<(crate::git::Item, String)>,
    pub stats: HashMap<Uuid, (u32, u32)>,
    pub prs: HashMap<Uuid, String>,
    pub previews: HashMap<Uuid, String>,
    pub screen: Screen,
    pub view: View,
    pub selection: Option<Selection>,
    pub dialog: Option<Dialog>,
    pub filter: Option<LineInput>,
    pub filter_editing: bool,
    pub tabs_focused: bool,
    pub subtabs_focused: bool,
    pub animations: bool,
    pub frame: u64,
    pub scanning: bool,
    pub collapsed: HashSet<Group>,
    pub folded_groups: HashSet<String>,
    pub sort: Sort,
    pub killed_sort: Sort,
    pub header: Option<Col>,
    pub last_attached: Option<Effect>,
    pending_g: bool,
    pub palette: Option<crate::ui::Palette>,
    pub history: Vec<crate::history::Killed>,
    pub overview: Option<crate::overview::Snapshot>,
    pub metrics_on: bool,
    pub budget: Option<f64>,
    pub convo: Option<Uuid>,
    restart_armed: Option<(Uuid, i64)>,
    away: Option<Selection>,
    pub convo_scroll: usize,
    pub convo_max: std::cell::Cell<usize>,
    pub transcripts: HashMap<Uuid, Result<Vec<crate::transcript::Entry>, String>>,
    pub message: Option<(String, i64)>,
    pub creating: HashSet<Uuid>,
    pub todos: Vec<Todo>,
    pub todo_view: Option<TodoView>,
    pub cwd: PathBuf,
    pub home: PathBuf,
    cursor: usize,
}

fn row_selection(r: &Row) -> Option<Selection> {
    match r {
        Row::Heading { group, .. } => Some(Selection::Heading(group.clone())),
        Row::ProjectGroup { name, .. } => Some(Selection::ProjectGroup(name.clone())),
        Row::Session(id) => Some(Selection::Session(*id)),
        Row::Killed(id) => Some(Selection::Killed(*id)),
        Row::Placeholder => None,
    }
}

fn same(r: &Row, sel: &Selection) -> bool {
    row_selection(r).as_ref() == Some(sel)
}

impl TodoView {
    pub fn new(group: Group) -> TodoView {
        TodoView {
            group,
            cursor: 0,
            scroll: 0,
            folded: HashSet::from([Stage::Done]),
        }
    }
}

impl App {
    pub fn new(state: State, cwd: PathBuf, home: PathBuf) -> App {
        let mut app = App {
            state,
            statuses: HashMap::new(),
            costs: HashMap::new(),
            spent: 0.0,
            usage: HashMap::new(),
            repos: Vec::new(),
            git: None,
            git_status: HashMap::new(),
            git_detail: None,
            stats: HashMap::new(),
            prs: HashMap::new(),
            previews: HashMap::new(),
            screen: Screen::Home,
            view: View::Live,
            selection: None,
            dialog: None,
            filter: None,
            filter_editing: false,
            tabs_focused: false,
            subtabs_focused: false,
            animations: false,
            frame: 0,
            scanning: false,
            collapsed: HashSet::new(),
            folded_groups: HashSet::new(),
            sort: Sort::default(),
            killed_sort: Sort::killed(),
            header: None,
            last_attached: None,
            pending_g: false,
            palette: None,
            history: Vec::new(),
            overview: None,
            metrics_on: true,
            budget: None,
            convo: None,
            restart_armed: None,
            away: None,
            convo_scroll: 0,
            convo_max: std::cell::Cell::new(0),
            transcripts: HashMap::new(),
            message: None,
            creating: HashSet::new(),
            todos: Vec::new(),
            todo_view: None,
            cwd,
            home,
            cursor: 0,
        };
        let rows = app.visible_rows();
        if let Some(i) = rows.iter().position(|r| matches!(r, Row::Session(_))) {
            app.cursor = i;
            app.selection = row_selection(&rows[i]);
        }
        app.sync_selection();
        app
    }

    pub fn labels(&self) -> HashMap<PathBuf, String> {
        rows::project_labels(&self.state.projects)
    }

    pub fn filter_text(&self) -> &str {
        self.filter.as_ref().map_or("", |f| f.text.as_str())
    }

    pub fn visible_rows(&self) -> Vec<Row> {
        let labels = self.labels();
        match self.screen {
            Screen::Home => rows::home_rows(
                &self.state,
                &labels,
                self.filter_text(),
                &self.collapsed,
                &self.folded_groups,
            ),
            Screen::Dashboard => vec![],
            Screen::Sessions if self.view == View::Live => {
                let mut ids = rows::dashboard_rows(&self.state, &labels, self.filter_text());
                dash::sort(self, &labels, &mut ids);
                ids.into_iter().map(Row::Session).collect()
            }
            Screen::Sessions => {
                let needle = self.filter_text().trim().to_lowercase();
                let hit = |t: &str| t.to_lowercase().contains(&needle);
                let mut list: Vec<&crate::history::Killed> = self
                    .history
                    .iter()
                    .filter(|k| {
                        needle.is_empty()
                            || hit(&k.name)
                            || hit(&rows::group_label(&k.group, &labels))
                            || k.branch.as_deref().is_some_and(hit)
                    })
                    .collect();
                dash::sort_killed(&labels, self.killed_sort, &mut list);
                list.into_iter().map(|k| Row::Killed(k.id)).collect()
            }
        }
    }

    pub fn on_killed(&self) -> bool {
        self.screen == Screen::Sessions && self.view == View::Killed
    }

    pub fn current_sort(&self) -> Sort {
        if self.view == View::Killed {
            self.killed_sort
        } else {
            self.sort
        }
    }

    fn unfocus(&mut self) {
        self.tabs_focused = false;
        self.subtabs_focused = false;
        self.header = None;
    }

    pub fn selected_index(&self) -> Option<usize> {
        let sel = self.selection.as_ref()?;
        self.visible_rows().iter().position(|r| same(r, sel))
    }

    pub fn longest_waiting(&self) -> Option<(Uuid, i64)> {
        self.state
            .sessions
            .iter()
            .filter(|s| rows::glyph(s, self.statuses.get(&s.id)) == rows::Glyph::Waiting)
            .filter_map(|s| self.statuses.get(&s.id).map(|st| (s.id, st.at)))
            .min_by_key(|(_, at)| *at)
    }

    pub fn sync_selection(&mut self) {
        if self.screen == Screen::Dashboard {
            return;
        }
        let on_history = self.on_killed();
        let wrong = match &self.selection {
            Some(Selection::Killed(_)) => !on_history,
            Some(_) => on_history,
            None => {
                !on_history
                    && matches!(self.away, Some(ref a) if !matches!(a, Selection::Killed(_)))
            }
        };
        if wrong {
            let back = self.away.take();
            self.away = self.selection.take();
            self.selection = back;
            self.cursor = 0;
        }
        let rows = self.visible_rows();
        if let Some(sel) = &self.selection
            && let Some(i) = rows.iter().position(|r| same(r, sel))
        {
            self.cursor = i;
            return;
        }
        if rows.is_empty() {
            self.selection = None;
            return;
        }
        self.cursor = self.cursor.min(rows.len() - 1);
        self.selection = row_selection(&rows[self.cursor]);
    }

    fn move_cursor(&mut self, delta: isize) {
        let rows = self.visible_rows();
        if delta < 0 && (rows.is_empty() || self.cursor == 0) {
            if self.screen == Screen::Sessions {
                self.header = Some(self.current_sort().col);
            } else {
                self.tabs_focused = true;
            }
            return;
        }
        if rows.is_empty() {
            return;
        }
        let i = (self.cursor as isize + delta).clamp(0, rows.len() as isize - 1) as usize;
        self.cursor = i;
        self.selection = row_selection(&rows[i]);
    }

    pub fn selected_session(&self) -> Option<&Session> {
        match &self.selection {
            Some(Selection::Session(id)) => self.state.session(*id),
            _ => None,
        }
    }

    pub fn flash(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), now()));
    }

    pub fn forget(&mut self, id: Uuid) {
        self.state.remove_session(id);
        self.statuses.remove(&id);
        self.costs.remove(&id);
        self.git_status.remove(&id);
        if self.git.as_ref().is_some_and(|g| g.id == id) {
            self.git = None;
        }
        self.usage.remove(&id);
        self.stats.remove(&id);
        self.prs.remove(&id);
        self.previews.remove(&id);
        self.creating.remove(&id);
        if matches!(self.last_attached, Some(Effect::Attach(l) | Effect::Shell(l)) if l == id) {
            self.last_attached = None;
        }
    }

    pub fn open_kill_confirm(&mut self, id: Uuid, plan: KillPlan) {
        self.dialog = Some(Dialog::ConfirmKill { id, plan });
    }

    pub fn animating(&self) -> bool {
        if !self.animations {
            return false;
        }
        self.frame < INTRO_FRAMES
            || self.scanning
            || !self.creating.is_empty()
            || self.state.sessions.iter().any(|s| {
                matches!(
                    rows::glyph(s, self.statuses.get(&s.id)),
                    rows::Glyph::Running | rows::Glyph::Waiting
                )
            })
    }

    pub fn git_rows(&self) -> Vec<GitRow> {
        let Some(view) = &self.git else {
            return vec![];
        };
        self.git_status
            .get(&view.id)
            .map(|s| git_view::rows(s, &view.collapsed))
            .unwrap_or_default()
    }

    fn git_detail_effect(&mut self) -> Vec<Effect> {
        let rows = self.git_rows();
        let Some(view) = &mut self.git else {
            return vec![];
        };
        view.scroll = 0;
        let item = rows.get(view.cursor).and_then(git_view::item);
        let current = self.git_detail.as_ref().map(|(i, _)| i);
        if item.as_ref() == current {
            return vec![];
        }
        self.git_detail = None;
        item.map(|i| Effect::GitDetail(view.id, i))
            .into_iter()
            .collect()
    }

    pub fn git_loaded(&mut self, id: Uuid) -> Vec<Effect> {
        let rows = self.git_rows();
        let Some(view) = &mut self.git else {
            return vec![];
        };
        if view.id != id {
            return vec![];
        }
        if !view.placed {
            view.placed = true;
            view.cursor = rows
                .iter()
                .position(|r| matches!(r, GitRow::Commit(_)))
                .or_else(|| rows.iter().position(git_view::selectable))
                .unwrap_or(0);
            return self.git_detail_effect();
        }
        if view.cursor >= rows.len() {
            view.cursor = rows.len().saturating_sub(1);
        }
        vec![]
    }

    fn git_move(&mut self, down: bool) -> Vec<Effect> {
        let rows = self.git_rows();
        let Some(view) = &mut self.git else {
            return vec![];
        };
        let next = if down {
            (view.cursor + 1..rows.len()).find(|&i| git_view::selectable(&rows[i]))
        } else {
            (0..view.cursor)
                .rev()
                .find(|&i| git_view::selectable(&rows[i]))
        };
        match next {
            Some(i) => {
                view.cursor = i;
                self.git_detail_effect()
            }
            None => vec![],
        }
    }

    fn close_git(&mut self) -> Vec<Effect> {
        self.git = None;
        self.git_detail = None;
        vec![]
    }

    fn git_jump(&mut self, last: bool) -> Vec<Effect> {
        let rows = self.git_rows();
        let mut picks = (0..rows.len()).filter(|&i| git_view::selectable(&rows[i]));
        let target = if last {
            picks.next_back()
        } else {
            picks.next()
        };
        match (target, &mut self.git) {
            (Some(i), Some(view)) => {
                view.cursor = i;
                self.git_detail_effect()
            }
            _ => vec![],
        }
    }

    fn git_key(&mut self, key: KeyEvent, ctrl: bool) -> Vec<Effect> {
        let id = self.git.as_ref().map(|g| g.id).unwrap_or_default();
        if std::mem::take(&mut self.pending_g) {
            return if key.code == KeyCode::Char('g') {
                self.git_jump(false)
            } else {
                vec![]
            };
        }
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => self.close_git(),
            KeyCode::Char('g') => {
                self.pending_g = true;
                vec![]
            }
            KeyCode::Char('G') => self.git_jump(true),
            KeyCode::Char('j') | KeyCode::Down => self.git_move(true),
            KeyCode::Char('k') | KeyCode::Up => self.git_move(false),
            KeyCode::Char('J') => {
                if let Some(v) = &mut self.git {
                    v.scroll = v.scroll.saturating_add(3);
                }
                vec![]
            }
            KeyCode::Char('K') => {
                if let Some(v) = &mut self.git {
                    v.scroll = v.scroll.saturating_sub(3);
                }
                vec![]
            }
            KeyCode::Tab => {
                let rows = self.git_rows();
                let Some(view) = &mut self.git else {
                    return vec![];
                };
                let Some(section) = git_view::section_of(&rows, view.cursor) else {
                    return vec![];
                };
                if !view.collapsed.remove(&section) {
                    view.collapsed.insert(section);
                }
                let rows = self.git_rows();
                if let Some(view) = &mut self.git {
                    view.cursor = rows
                        .iter()
                        .position(|r| matches!(r, GitRow::Heading(s, _) if *s == section))
                        .unwrap_or(0);
                }
                self.git_detail_effect()
            }
            KeyCode::Enter => {
                let rows = self.git_rows();
                let cursor = self.git.as_ref().map_or(0, |g| g.cursor);
                rows.get(cursor)
                    .and_then(git_view::item)
                    .map(|i| Effect::GitPager(id, i))
                    .into_iter()
                    .collect()
            }
            KeyCode::Char(c) if matches!(keys::action(c), Some(Action::Quit | Action::Help)) => {
                self.list_key(key, ctrl)
            }
            _ => vec![],
        }
    }

    fn reorder(&mut self, delta: isize) -> Vec<Effect> {
        if self.screen != Screen::Home {
            return vec![];
        }
        let moved = match &self.selection {
            Some(Selection::Session(id)) => {
                self.state.move_session(*id, delta);
                true
            }
            Some(Selection::Heading(Group::Project(p))) => {
                let p = p.clone();
                self.state.move_project(&p, delta);
                true
            }
            Some(Selection::ProjectGroup(name)) => {
                let name = name.clone();
                self.state.move_group(&name, delta);
                true
            }
            _ => false,
        };
        self.sync_selection();
        if moved { vec![Effect::Save] } else { vec![] }
    }

    pub fn killed(&self, id: Uuid) -> Option<&crate::history::Killed> {
        self.history.iter().find(|k| k.id == id)
    }

    pub fn drop_record(&mut self, id: Uuid) {
        self.history.retain(|k| k.id != id);
        self.transcripts.remove(&id);
        if self.convo == Some(id) {
            self.convo = None;
        }
        self.sync_selection();
    }

    fn selected_killed(&self) -> Option<Uuid> {
        match self.selection {
            Some(Selection::Killed(id)) => Some(id),
            _ => None,
        }
    }

    fn show_convo(&mut self, id: Uuid) -> Vec<Effect> {
        if self.convo != Some(id) {
            self.convo_scroll = 0;
        }
        self.convo = Some(id);
        match self.killed(id) {
            Some(k) if !self.transcripts.contains_key(&id) => {
                vec![Effect::LoadTranscript(id, k.conversations.clone())]
            }
            _ => vec![],
        }
    }

    fn convo_key(&mut self, key: KeyEvent, ctrl: bool) -> Option<Vec<Effect>> {
        if ctrl {
            return None;
        }
        let max = self.convo_max.get();
        if std::mem::take(&mut self.pending_g) {
            if key.code == KeyCode::Char('g') {
                self.convo_scroll = 0;
            }
            return Some(vec![]);
        }
        let out = match key.code {
            KeyCode::Tab | KeyCode::Char('q') | KeyCode::Esc => {
                self.convo = None;
                vec![]
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.convo_scroll = (self.convo_scroll + 1).min(max);
                vec![]
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.convo_scroll = self.convo_scroll.saturating_sub(1);
                vec![]
            }
            KeyCode::Char('J') => {
                self.convo_scroll = (self.convo_scroll + CONVO_JUMP).min(max);
                vec![]
            }
            KeyCode::Char('K') => {
                self.convo_scroll = self.convo_scroll.saturating_sub(CONVO_JUMP);
                vec![]
            }
            KeyCode::Char('G') => {
                self.convo_scroll = max;
                vec![]
            }
            KeyCode::Char('g') => {
                self.pending_g = true;
                vec![]
            }
            _ => return None,
        };
        Some(out)
    }

    fn jump(&mut self, last: bool) {
        let rows = self.visible_rows();
        if rows.is_empty() {
            return;
        }
        self.cursor = if last { rows.len() - 1 } else { 0 };
        self.selection = row_selection(&rows[self.cursor]);
        self.unfocus();
    }

    fn go_back(&mut self) -> Vec<Effect> {
        let target = self.last_attached.clone();
        let id = match &target {
            Some(Effect::Attach(id) | Effect::Shell(id)) => *id,
            _ => {
                self.flash("no session to go back to yet");
                return vec![];
            }
        };
        let Some(paused) = self.state.session(id).map(|s| s.paused) else {
            self.last_attached = None;
            self.flash("no session to go back to yet");
            return vec![];
        };
        self.selection = Some(Selection::Session(id));
        self.unfocus();
        if self.on_killed() {
            self.view = View::Live;
            self.convo = None;
        }
        self.sync_selection();
        let mut out = vec![];
        if paused {
            out.push(Effect::Resume(id));
        }
        out.extend(target);
        out
    }

    pub fn columns(&self) -> Vec<Col> {
        let labels = self.labels();
        let rows = self.visible_rows();
        if self.view == View::Killed {
            let list: Vec<&crate::history::Killed> = rows
                .iter()
                .filter_map(|r| match r {
                    Row::Killed(id) => self.killed(*id),
                    _ => None,
                })
                .collect();
            return dash::visible_killed(&labels, &list);
        }
        let ids: Vec<Uuid> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Session(id) => Some(*id),
                _ => None,
            })
            .collect();
        dash::visible(self, &labels, &ids)
    }

    fn step_column(&self, from: Col, delta: isize) -> Col {
        let cols = self.columns();
        let at = cols.iter().position(|c| *c == from).unwrap_or(0) as isize;
        cols[(at + delta).clamp(0, cols.len() as isize - 1) as usize]
    }

    pub fn selected_group(&self) -> Option<Group> {
        match &self.selection {
            Some(Selection::Heading(g)) => Some(g.clone()),
            Some(Selection::Session(id)) => self.state.session(*id).map(|s| s.group.clone()),
            Some(Selection::ProjectGroup(_)) => None,
            Some(Selection::Killed(_)) | None => Some(Group::Global),
        }
    }

    fn capture(&mut self) {
        let group = match &self.todo_view {
            Some(v) => v.group.clone(),
            None => self.selected_group().unwrap_or(Group::Global),
        };
        self.dialog = Some(Dialog::Todo {
            target: TodoTarget::New { group },
            input: LineInput::default(),
        });
    }

    pub fn todos_in<'a>(&'a self, group: &'a Group) -> impl Iterator<Item = &'a Todo> {
        self.todos.iter().filter(move |t| t.group == *group)
    }

    pub fn open_todos(&self, group: &Group) -> usize {
        self.todos_in(group)
            .filter(|t| t.stage == Stage::Open)
            .count()
    }

    pub fn todo(&self, id: Uuid) -> Option<&Todo> {
        self.todos.iter().find(|t| t.id == id)
    }

    pub fn started_todo(&self, session: Uuid) -> Option<&Todo> {
        self.todos
            .iter()
            .find(|t| t.stage == Stage::Started && t.session == Some(session))
    }

    pub fn todo_rows(&self) -> Vec<TodoRow> {
        self.todo_view
            .as_ref()
            .map_or_else(Vec::new, |v| self.todo_rows_for(v))
    }

    pub fn todo_rows_for(&self, view: &TodoView) -> Vec<TodoRow> {
        let mut rows = vec![];
        for stage in todo::STAGES {
            let items: Vec<Uuid> = self
                .todos_in(&view.group)
                .filter(|t| t.stage == stage)
                .map(|t| t.id)
                .collect();
            if items.is_empty() {
                continue;
            }
            rows.push(TodoRow::Heading(stage, items.len()));
            if !view.folded.contains(&stage) {
                rows.extend(items.into_iter().map(TodoRow::Item));
            }
        }
        rows
    }

    pub fn selected_todo_row(&self) -> Option<TodoRow> {
        let cursor = self.todo_view.as_ref()?.cursor;
        self.todo_rows().get(cursor).copied()
    }

    pub fn selected_todo(&self) -> Option<&Todo> {
        match self.selected_todo_row()? {
            TodoRow::Item(id) => self.todo(id),
            TodoRow::Heading(..) => None,
        }
    }

    pub fn sync_todo_view(&mut self) {
        let len = self.todo_rows().len();
        if let Some(v) = &mut self.todo_view {
            v.cursor = v.cursor.min(len.saturating_sub(1));
        }
    }

    fn todo_cursor(&mut self, to: impl FnOnce(usize, usize) -> usize) {
        let len = self.todo_rows().len();
        if let Some(v) = &mut self.todo_view {
            let next = to(v.cursor, len).min(len.saturating_sub(1));
            if next != v.cursor {
                v.cursor = next;
                v.scroll = 0;
            }
        }
    }

    fn fold_todo_section(&mut self) {
        let rows = self.todo_rows();
        let Some(v) = &mut self.todo_view else {
            return;
        };
        let Some(stage) = rows[..(v.cursor + 1).min(rows.len())]
            .iter()
            .rev()
            .find_map(|r| match r {
                TodoRow::Heading(stage, _) => Some(*stage),
                TodoRow::Item(_) => None,
            })
        else {
            return;
        };
        if !v.folded.remove(&stage) {
            v.folded.insert(stage);
        }
        let rows = self.todo_rows();
        if let Some(v) = &mut self.todo_view {
            v.cursor = rows
                .iter()
                .position(|r| matches!(r, TodoRow::Heading(s, _) if *s == stage))
                .unwrap_or(0);
        }
    }

    fn run_todo(&mut self) -> Vec<Effect> {
        let Some(t) = self.selected_todo().cloned() else {
            self.fold_todo_section();
            return vec![];
        };
        match t.stage {
            Stage::Open => {
                self.dialog = Some(Dialog::NewSession {
                    group: t.group.clone(),
                    input: LineInput::new(todo::session_name(&t.text, TODO_NAME_MAX)),
                    in_place: false,
                    todo: Some(t.id),
                });
                vec![]
            }
            Stage::Started => {
                let Some(s) = t.session.and_then(|id| self.state.session(id)) else {
                    self.flash("its session is gone, d to reopen or mark done");
                    return vec![];
                };
                let mut out = vec![];
                if s.paused {
                    out.push(Effect::Resume(s.id));
                }
                out.push(Effect::Attach(s.id));
                self.last_attached = Some(Effect::Attach(s.id));
                out
            }
            Stage::Done => vec![],
        }
    }

    fn todo_key(&mut self, key: KeyEvent, ctrl: bool) -> Vec<Effect> {
        if std::mem::take(&mut self.pending_g) {
            if key.code == KeyCode::Char('g') {
                self.todo_cursor(|_, _| 0);
            }
            return vec![];
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            let delta = match key.code {
                KeyCode::Char('j') | KeyCode::Down => 1,
                KeyCode::Char('k') | KeyCode::Up => -1,
                _ => return vec![],
            };
            return match self.selected_todo() {
                Some(t) => vec![Effect::Todo(todo::Op::Move(t.id, delta))],
                None => vec![],
            };
        }
        if ctrl {
            return vec![];
        }
        let selected = self.selected_todo().map(|t| t.id);
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => self.todo_view = None,
            KeyCode::Char('j') | KeyCode::Down => self.todo_cursor(|c, _| c + 1),
            KeyCode::Char('k') | KeyCode::Up => self.todo_cursor(|c, _| c.saturating_sub(1)),
            KeyCode::Char('g') => self.pending_g = true,
            KeyCode::Char('G') => self.todo_cursor(|_, len| len.saturating_sub(1)),
            KeyCode::Char('J') => {
                if let Some(v) = &mut self.todo_view {
                    v.scroll = v.scroll.saturating_add(3);
                }
            }
            KeyCode::Char('K') => {
                if let Some(v) = &mut self.todo_view {
                    v.scroll = v.scroll.saturating_sub(3);
                }
            }
            KeyCode::Tab => self.fold_todo_section(),
            KeyCode::Enter => return self.run_todo(),
            KeyCode::Char('e') => {
                if let Some(t) = self.selected_todo() {
                    self.dialog = Some(Dialog::Todo {
                        target: TodoTarget::Edit(t.id),
                        input: LineInput::new(t.text.clone()),
                    });
                }
            }
            KeyCode::Char('d') => {
                if let Some(id) = selected {
                    return vec![Effect::Todo(todo::Op::ToggleDone(id, now()))];
                }
            }
            KeyCode::Char('x') => {
                if let Some(id) = selected {
                    self.dialog = Some(Dialog::DeleteTodo(id));
                }
            }
            KeyCode::Char(c) if matches!(keys::action(c), Some(Action::Quit | Action::Help)) => {
                return self.list_key(key, ctrl);
            }
            _ => {}
        }
        vec![]
    }

    fn after(&mut self, f: impl FnOnce(&mut Self)) -> Vec<Effect> {
        f(self);
        self.sync_selection();
        vec![]
    }

    fn shift_tab(&mut self, by: usize) {
        let i = TABS
            .iter()
            .position(|(s, _)| *s == self.screen)
            .unwrap_or(0);
        self.screen = TABS[(i + by) % TABS.len()].0;
        self.header = None;
    }

    fn fold_up(&mut self) {
        match self.selection.clone() {
            Some(Selection::Session(id)) => {
                if let Some(s) = self.state.session(id) {
                    self.selection = Some(Selection::Heading(s.group.clone()));
                }
            }
            Some(Selection::Heading(g)) if !self.collapsed.contains(&g) => {
                self.collapsed.insert(g);
            }
            Some(Selection::Heading(_)) => {
                if let Some(name) = self.group_of_selection() {
                    self.selection = Some(Selection::ProjectGroup(name));
                }
            }
            Some(Selection::ProjectGroup(name)) => {
                self.folded_groups.insert(name);
            }
            Some(Selection::Killed(_)) | None => {}
        }
    }

    fn toggle_all(&mut self) {
        let mut headings: Vec<Group> = self
            .state
            .projects
            .iter()
            .map(|p| Group::Project(p.path.clone()))
            .collect();
        if self.state.sessions_in(&Group::Global).next().is_some() {
            headings.push(Group::Global);
        }
        let groups: Vec<String> = self.state.groups.iter().map(|g| g.name.clone()).collect();
        let groups_folded =
            !groups.is_empty() && groups.iter().all(|g| self.folded_groups.contains(g));
        let projects_folded = headings.iter().all(|h| self.collapsed.contains(h));
        if groups_folded || (projects_folded && groups.is_empty()) {
            self.collapsed.clear();
            self.folded_groups.clear();
        } else if projects_folded {
            self.folded_groups.extend(groups);
        } else {
            self.collapsed.extend(headings);
            self.folded_groups.clear();
        }
        self.climb_out_of_folds();
    }

    fn climb_out_of_folds(&mut self) {
        if let Some(Selection::Session(id)) = self.selection
            && let Some(s) = self.state.session(id)
            && self.collapsed.contains(&s.group)
        {
            self.selection = Some(Selection::Heading(s.group.clone()));
        }
        if let Some(g) = self.group_of_selection()
            && self.folded_groups.contains(&g)
        {
            self.selection = Some(Selection::ProjectGroup(g));
        }
    }

    fn show_todos(&mut self, group: Group) {
        self.git = None;
        self.git_detail = None;
        self.todo_view = Some(TodoView::new(group));
        let first = self
            .todo_rows()
            .iter()
            .position(|r| matches!(r, TodoRow::Item(_)));
        if let (Some(i), Some(v)) = (first, &mut self.todo_view) {
            v.cursor = i;
        }
    }

    pub fn group_of_selection(&self) -> Option<String> {
        let path = match self.selection.as_ref()? {
            Selection::ProjectGroup(name) => return Some(name.clone()),
            Selection::Heading(Group::Project(p)) => p,
            Selection::Session(id) => match &self.state.session(*id)?.group {
                Group::Project(p) => p,
                Group::Global => return None,
            },
            _ => return None,
        };
        self.state.group_of(path).map(String::from)
    }

    fn shift_view(&mut self, by: usize) {
        let i = VIEWS.iter().position(|(v, _)| *v == self.view).unwrap_or(0);
        self.view = VIEWS[(i + by) % VIEWS.len()].0;
        self.convo = None;
        self.header = None;
    }

    fn toggle_sort(&mut self, col: Col) {
        if self.view == View::Killed {
            self.killed_sort = self.killed_sort.toggle(col);
        } else {
            self.sort = self.sort.toggle(col);
        }
    }

    pub fn picker_matches(&self, query: &str) -> Vec<PickerMatch> {
        let here = self
            .repos
            .iter()
            .filter(|r| self.cwd.starts_with(r))
            .max_by_key(|r| r.as_os_str().len());
        let mut repos: Vec<(&PathBuf, bool)> = here
            .into_iter()
            .chain(self.repos.iter().filter(|r| Some(*r) != here))
            .map(|r| (r, self.state.projects.iter().any(|p| &p.path == r)))
            .collect();
        repos.sort_by_key(|(_, added)| *added);
        let candidates: Vec<String> = repos.iter().map(|(r, _)| self.tilde(r)).collect();
        picker::rank(query.trim(), &candidates)
            .into_iter()
            .take(PICKER_ROWS)
            .map(|i| PickerMatch {
                path: candidates[i].clone(),
                added: repos[i].1,
            })
            .collect()
    }

    pub fn tilde_path(&self, p: &std::path::Path) -> String {
        self.tilde(p)
    }

    fn tilde(&self, p: &std::path::Path) -> String {
        match p.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => p.display().to_string(),
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if key.kind == KeyEventKind::Release {
            return vec![];
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return vec![Effect::Quit];
        }
        if let Some(dialog) = self.dialog.take() {
            return self.dialog_key(dialog, key);
        }
        if self.filter_editing {
            return self.filter_key(key);
        }
        if ctrl && key.code == KeyCode::Char('q') {
            return self.go_back();
        }
        if key.modifiers.contains(KeyModifiers::ALT) && key.code == KeyCode::Char('n') {
            self.capture();
            return vec![];
        }
        if self.todo_view.is_some() {
            return self.todo_key(key, ctrl);
        }
        if self.git.is_some() {
            return self.git_key(key, ctrl);
        }
        if self.convo.is_some()
            && self.on_killed()
            && !self.tabs_focused
            && !self.subtabs_focused
            && let Some(out) = self.convo_key(key, ctrl)
        {
            return out;
        }
        self.list_key(key, ctrl)
    }

    fn dialog_key(&mut self, dialog: Dialog, key: KeyEvent) -> Vec<Effect> {
        if key.code == KeyCode::Esc {
            return vec![];
        }
        match dialog {
            Dialog::Help => vec![],
            Dialog::ConfirmKill { id, plan } => match key.code {
                KeyCode::Char('y') | KeyCode::Enter => vec![Effect::Kill(id)],
                KeyCode::Char('n') => vec![],
                _ => {
                    self.dialog = Some(Dialog::ConfirmKill { id, plan });
                    vec![]
                }
            },
            Dialog::DeleteRecord { id, mut input } => {
                if key.code == KeyCode::Enter {
                    if input.text.trim() == "delete" {
                        return vec![Effect::DeleteRecord(id)];
                    }
                } else {
                    input.handle(key);
                }
                self.dialog = Some(Dialog::DeleteRecord { id, input });
                vec![]
            }
            Dialog::NewSession {
                group,
                mut input,
                mut in_place,
                todo,
            } => {
                match key.code {
                    KeyCode::Enter => {
                        let name = input.text.trim().to_string();
                        if !name.is_empty() {
                            return vec![Effect::Create {
                                group,
                                name,
                                in_place,
                                todo,
                            }];
                        }
                    }
                    KeyCode::Tab if matches!(group, Group::Project(_)) => in_place = !in_place,
                    _ => {
                        input.handle(key);
                    }
                }
                self.dialog = Some(Dialog::NewSession {
                    group,
                    input,
                    in_place,
                    todo,
                });
                vec![]
            }
            Dialog::Todo { target, mut input } => {
                match crate::capture::draft_key(&mut input, key) {
                    crate::capture::Draft::Save => {
                        let op = match target {
                            TodoTarget::New { group } => {
                                todo::Op::Add(Todo::new(&input.text, group, None, now()))
                            }
                            TodoTarget::Edit(id) => todo::Op::Edit(id, input.text),
                        };
                        return vec![Effect::Todo(op)];
                    }
                    crate::capture::Draft::Cancel => return vec![],
                    crate::capture::Draft::Editor => {
                        return vec![Effect::TodoEditor(target, input.text)];
                    }
                    crate::capture::Draft::Typing => {}
                }
                self.dialog = Some(Dialog::Todo { target, input });
                vec![]
            }
            Dialog::DeleteTodo(id) => match key.code {
                KeyCode::Char('y') | KeyCode::Enter => vec![Effect::Todo(todo::Op::Delete(id))],
                KeyCode::Char('n') => vec![],
                _ => {
                    self.dialog = Some(Dialog::DeleteTodo(id));
                    vec![]
                }
            },
            Dialog::Rename { id, mut input } => {
                if key.code == KeyCode::Enter {
                    let name = input.text.trim().to_string();
                    if !name.is_empty() {
                        self.state.rename(id, name);
                        return vec![Effect::Save];
                    }
                } else {
                    input.handle(key);
                }
                self.dialog = Some(Dialog::Rename { id, input });
                vec![]
            }
            Dialog::AddProject {
                mut input,
                mut selected,
                group,
            } => {
                let matches = self.picker_matches(&input.text);
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                let typed = input.text.trim();
                let path_like = typed.starts_with(['/', '~', '.']);
                match key.code {
                    KeyCode::Enter => {
                        let existing = path_like && expand_tilde(typed, &self.home).is_dir();
                        let text = matches
                            .get(selected)
                            .filter(|_| !existing)
                            .map(|m| m.path.clone())
                            .unwrap_or_else(|| typed.to_string());
                        if !text.is_empty() {
                            return vec![Effect::AddProject(
                                expand_tilde(&text, &self.home),
                                group,
                            )];
                        }
                    }
                    KeyCode::Up => selected = selected.saturating_sub(1),
                    KeyCode::Char('p' | 'k') if ctrl => selected = selected.saturating_sub(1),
                    KeyCode::Down => selected = (selected + 1).min(matches.len().saturating_sub(1)),
                    KeyCode::Char('n' | 'j') if ctrl => {
                        selected = (selected + 1).min(matches.len().saturating_sub(1))
                    }
                    KeyCode::Tab => {
                        input = match matches.get(selected).filter(|_| !path_like) {
                            Some(m) => LineInput::new(m.path.clone()),
                            None => LineInput::new(complete_path(&input.text, &self.home)),
                        };
                        selected = 0;
                    }
                    _ => {
                        input.handle(key);
                        selected = 0;
                    }
                }
                self.dialog = Some(Dialog::AddProject {
                    input,
                    selected,
                    group,
                });
                vec![]
            }
            Dialog::NewGroup { after, mut input } => {
                if key.code == KeyCode::Enter {
                    match self.state.add_group(&input.text, after.as_deref()) {
                        Ok(name) => {
                            self.selection = Some(Selection::ProjectGroup(name));
                            self.sync_selection();
                            return vec![Effect::Save];
                        }
                        Err(e) => self.flash(e),
                    }
                } else {
                    input.handle(key);
                }
                self.dialog = Some(Dialog::NewGroup { after, input });
                vec![]
            }
            Dialog::RenameGroup { name, mut input } => {
                if key.code == KeyCode::Enter {
                    match self.state.rename_group(&name, &input.text) {
                        Ok(new) => {
                            if self.folded_groups.remove(&name) {
                                self.folded_groups.insert(new.clone());
                            }
                            self.selection = Some(Selection::ProjectGroup(new));
                            self.sync_selection();
                            return vec![Effect::Save];
                        }
                        Err(e) => self.flash(e),
                    }
                } else {
                    input.handle(key);
                }
                self.dialog = Some(Dialog::RenameGroup { name, input });
                vec![]
            }
            Dialog::MoveProject {
                path,
                mut input,
                mut selected,
            } => {
                let choices = self.group_choices(&path, &input.text);
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                let last = choices.len().saturating_sub(1);
                match key.code {
                    KeyCode::Enter => {
                        if let Some(choice) = choices.get(selected) {
                            let target = choice.clone();
                            if let Some(g) = &target {
                                self.folded_groups.remove(g);
                            }
                            self.state.set_group(&path, target);
                            self.sync_selection();
                            return vec![Effect::Save];
                        }
                    }
                    KeyCode::Up => selected = selected.saturating_sub(1),
                    KeyCode::Char('p' | 'k') if ctrl => selected = selected.saturating_sub(1),
                    KeyCode::Down => selected = (selected + 1).min(last),
                    KeyCode::Char('n' | 'j') if ctrl => selected = (selected + 1).min(last),
                    _ => {
                        input.handle(key);
                        selected = 0;
                    }
                }
                self.dialog = Some(Dialog::MoveProject {
                    path,
                    input,
                    selected,
                });
                vec![]
            }
        }
    }

    pub fn group_choices(&self, path: &std::path::Path, query: &str) -> Vec<Option<String>> {
        let current = self.state.group_of(path);
        let mut choices: Vec<Option<String>> = self
            .state
            .groups
            .iter()
            .filter(|g| Some(g.name.as_str()) != current)
            .map(|g| Some(g.name.clone()))
            .collect();
        if current.is_some() {
            choices.push(None);
        }
        let labels: Vec<String> = choices
            .iter()
            .map(|c| c.as_deref().unwrap_or(NO_GROUP).to_string())
            .collect();
        picker::rank(query.trim(), &labels)
            .into_iter()
            .take(PICKER_ROWS)
            .map(|i| choices[i].clone())
            .collect()
    }

    fn filter_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('j') if ctrl => self.move_cursor(1),
            KeyCode::Char('k') if ctrl => {
                if self.cursor > 0 {
                    self.move_cursor(-1);
                }
            }
            KeyCode::Enter => {
                self.filter_editing = false;
                if self.filter_text().is_empty() {
                    self.filter = None;
                }
            }
            KeyCode::Esc => {
                self.filter_editing = false;
                self.filter = None;
            }
            _ => {
                if let Some(f) = &mut self.filter {
                    f.handle(key);
                }
            }
        }
        self.sync_selection();
        vec![]
    }

    fn list_key(&mut self, key: KeyEvent, ctrl: bool) -> Vec<Effect> {
        if key.modifiers.contains(KeyModifiers::ALT) {
            let delta = match key.code {
                KeyCode::Char('j') | KeyCode::Down => 1,
                KeyCode::Char('k') | KeyCode::Up => -1,
                _ => return vec![],
            };
            return self.reorder(delta);
        }
        if !ctrl && std::mem::take(&mut self.pending_g) {
            if key.code == KeyCode::Char('g') {
                return self.after(|a| a.jump(false));
            }
            return vec![];
        }
        if self.tabs_focused && !ctrl {
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    return self.after(|a| a.shift_tab(TABS.len() - 1));
                }
                KeyCode::Char('l') | KeyCode::Right | KeyCode::Tab => {
                    return self.after(|a| a.shift_tab(1));
                }
                KeyCode::Char('k') | KeyCode::Up => return vec![],
                KeyCode::Char('j') | KeyCode::Down | KeyCode::Enter => {
                    return self.after(|a| {
                        a.tabs_focused = false;
                        if a.screen == Screen::Sessions {
                            a.subtabs_focused = true;
                        } else {
                            a.cursor = 0;
                            a.selection = None;
                        }
                    });
                }
                _ => {}
            }
        }
        if self.subtabs_focused && !ctrl {
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    return self.after(|a| a.shift_view(VIEWS.len() - 1));
                }
                KeyCode::Char('l') | KeyCode::Right | KeyCode::Tab => {
                    return self.after(|a| a.shift_view(1));
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    return self.after(|a| {
                        a.subtabs_focused = false;
                        a.tabs_focused = true;
                    });
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    return self.after(|a| {
                        a.subtabs_focused = false;
                        if a.convo.is_none() {
                            a.header = Some(a.current_sort().col);
                        }
                    });
                }
                KeyCode::Enter => {
                    return self.after(|a| {
                        a.subtabs_focused = false;
                        a.cursor = 0;
                        a.selection = None;
                    });
                }
                _ => {}
            }
        }
        if let Some(col) = self.header
            && !ctrl
            && !self.tabs_focused
            && !self.subtabs_focused
        {
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    return self.after(|a| a.header = Some(a.step_column(col, -1)));
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    return self.after(|a| a.header = Some(a.step_column(col, 1)));
                }
                KeyCode::Enter => return self.after(|a| a.toggle_sort(col)),
                KeyCode::Char('k') | KeyCode::Up => {
                    return self.after(|a| {
                        a.header = None;
                        a.subtabs_focused = true;
                    });
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    return self.after(|a| {
                        a.header = None;
                        a.cursor = 0;
                        a.selection = None;
                    });
                }
                _ => {}
            }
        }
        let on_rows = self.header.is_none() && !self.tabs_focused && !self.subtabs_focused;
        if self.screen == Screen::Dashboard && on_rows && !ctrl {
            match key.code {
                KeyCode::Char('k') | KeyCode::Up => self.tabs_focused = true,
                KeyCode::Enter | KeyCode::Char('l') => {
                    if let Some((id, _)) = self.longest_waiting() {
                        self.last_attached = Some(Effect::Attach(id));
                        return vec![Effect::Attach(id)];
                    }
                    self.flash("no session is waiting");
                }
                KeyCode::Char('j' | 'g' | 'G' | '/') | KeyCode::Down | KeyCode::Tab => {}
                _ => return self.list_key_rest(key, ctrl, false),
            }
            return vec![];
        }
        self.list_key_rest(key, ctrl, on_rows)
    }

    fn list_key_rest(&mut self, key: KeyEvent, ctrl: bool, on_rows: bool) -> Vec<Effect> {
        let session = self.selected_session().filter(|_| on_rows).cloned();
        let heading = match &self.selection {
            Some(Selection::Heading(g)) if on_rows => Some(g.clone()),
            _ => None,
        };
        let group_heading = match &self.selection {
            Some(Selection::ProjectGroup(name)) if on_rows => Some(name.clone()),
            _ => None,
        };
        let home = self.screen == Screen::Home;
        let mut out = vec![];
        let busy = session
            .as_ref()
            .is_some_and(|s| self.creating.contains(&s.id));
        let action = match key.code {
            KeyCode::Char(c) if !ctrl => keys::action(c),
            _ => None,
        };
        let guarded = matches!(action, Some(Action::Kill | Action::Pause | Action::Restart));
        if busy && guarded {
            self.flash("still busy, try again in a moment");
            return out;
        }
        if action == Some(Action::Quit) && !self.creating.is_empty() {
            self.flash("sessions are still starting or stopping");
            return out;
        }
        if let Some(action) = action {
            match action {
                Action::Kill => {
                    if let Some(s) = &session {
                        out.push(Effect::PrepareKill(s.id));
                    } else if let Some(id) = self.selected_killed().filter(|_| on_rows) {
                        self.dialog = Some(Dialog::DeleteRecord {
                            id,
                            input: LineInput::default(),
                        });
                    }
                }
                Action::RemoveProject if group_heading.is_some() => {
                    let name = group_heading.clone().unwrap_or_default();
                    match self.state.remove_group(&name) {
                        Ok(()) => {
                            self.folded_groups.remove(&name);
                            out.push(Effect::Save);
                        }
                        Err(_) => self.flash(format!(
                            "group has projects, move them out with {}",
                            keys::label(Action::MoveProject)
                        )),
                    }
                }
                Action::RemoveProject => {
                    let group = heading
                        .clone()
                        .or_else(|| session.as_ref().map(|s| s.group.clone()));
                    match group {
                        Some(Group::Project(p)) => match self.state.remove_project(&p) {
                            Ok(()) => out.push(Effect::Save),
                            Err(_) => self.flash(format!(
                                "project has sessions, kill them with {} first",
                                keys::label(Action::Kill)
                            )),
                        },
                        Some(Group::Global) => self.flash("global sessions aren't a project"),
                        None => {}
                    }
                }
                Action::New if home && group_heading.is_some() => {
                    self.flash("pick a project in the group to start a session");
                }
                Action::New => {
                    let group = match (&heading, &session) {
                        _ if !home => Group::Global,
                        (Some(g @ Group::Project(_)), _) => g.clone(),
                        (_, Some(s)) => s.group.clone(),
                        _ => Group::Global,
                    };
                    self.dialog = Some(Dialog::NewSession {
                        group,
                        input: LineInput::default(),
                        in_place: false,
                        todo: None,
                    });
                }
                Action::AddProject => {
                    let group = if home && on_rows {
                        self.group_of_selection()
                    } else {
                        None
                    };
                    self.dialog = Some(Dialog::AddProject {
                        input: LineInput::default(),
                        selected: 0,
                        group,
                    });
                    self.scanning = true;
                    out.push(Effect::ScanRepos);
                }
                Action::Rename => {
                    if let Some(s) = &session {
                        self.dialog = Some(Dialog::Rename {
                            id: s.id,
                            input: LineInput::new(s.name.clone()),
                        });
                    } else if let Some(name) = &group_heading {
                        self.dialog = Some(Dialog::RenameGroup {
                            name: name.clone(),
                            input: LineInput::new(name.clone()),
                        });
                    }
                }
                Action::NewGroup => {
                    let after = if home && on_rows {
                        self.group_of_selection()
                    } else {
                        None
                    };
                    self.dialog = Some(Dialog::NewGroup {
                        after,
                        input: LineInput::default(),
                    });
                }
                Action::MoveProject => {
                    let project = match (&heading, &session) {
                        _ if !home => None,
                        (Some(Group::Project(p)), _) => Some(p.clone()),
                        (_, Some(s)) => match &s.group {
                            Group::Project(p) => Some(p.clone()),
                            Group::Global => None,
                        },
                        _ => None,
                    };
                    match project {
                        None if heading.is_some() || session.is_some() => {
                            self.flash("global sessions aren't a project")
                        }
                        None => {}
                        Some(_) if self.state.groups.is_empty() => self.flash(format!(
                            "no groups yet, make one with {}",
                            keys::label(Action::NewGroup)
                        )),
                        Some(path) => {
                            self.dialog = Some(Dialog::MoveProject {
                                path,
                                input: LineInput::default(),
                                selected: 0,
                            });
                        }
                    }
                }
                Action::Restart => {
                    if let Some(s) = &session {
                        if s.paused {
                            out.push(Effect::Resume(s.id));
                        } else {
                            let busy = matches!(
                                rows::glyph(s, self.statuses.get(&s.id)),
                                rows::Glyph::Running | rows::Glyph::Waiting
                            );
                            let t = crate::format::now();
                            let armed = self.restart_armed.take().is_some_and(|(id, at)| {
                                id == s.id && t - at < RESTART_CONFIRM_SECS
                            });
                            if busy && !armed {
                                self.restart_armed = Some((s.id, t));
                                self.flash(format!(
                                    "Claude is busy, press {} again to restart anyway",
                                    keys::label(Action::Restart)
                                ));
                            } else {
                                out.push(Effect::Restart(s.id));
                            }
                        }
                    }
                }
                Action::Pause => {
                    if let Some(s) = &session {
                        out.push(if s.paused {
                            Effect::Resume(s.id)
                        } else {
                            Effect::Pause(s.id)
                        });
                    }
                }
                Action::Shell => {
                    if let Some(s) = &session {
                        if s.paused {
                            out.push(Effect::Resume(s.id));
                        }
                        out.push(Effect::Shell(s.id));
                        self.last_attached = Some(Effect::Shell(s.id));
                    }
                }
                Action::Diff => match &session {
                    Some(s) if s.group == Group::Global => {
                        self.flash("global sessions have no diff")
                    }
                    Some(s) => out.push(Effect::Diff(s.id)),
                    None => {}
                },
                Action::Filter => {
                    self.filter = Some(self.filter.take().unwrap_or_default());
                    self.filter_editing = true;
                }
                Action::Help => self.dialog = Some(Dialog::Help),
                Action::Quit => out.push(Effect::Quit),
            }
            self.sync_selection();
            return out;
        }
        match key.code {
            _ if ctrl => {}
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Char('l') if home && (heading.is_some() || group_heading.is_some()) => {
                if let Some(g) = &heading
                    && !self.collapsed.remove(g)
                {
                    self.show_todos(g.clone());
                }
                if let Some(name) = &group_heading {
                    self.folded_groups.remove(name);
                }
            }
            KeyCode::Enter | KeyCode::Char('l') => {
                if let Some(s) = &session {
                    if s.paused {
                        out.push(Effect::Resume(s.id));
                    }
                    out.push(Effect::Attach(s.id));
                    self.last_attached = Some(Effect::Attach(s.id));
                }
            }
            KeyCode::Char('h') if home => self.fold_up(),
            KeyCode::BackTab
                if home && (session.is_some() || heading.is_some() || group_heading.is_some()) =>
            {
                self.toggle_all();
            }
            KeyCode::Tab if self.on_killed() => {
                if let Some(id) = self.selected_killed().filter(|_| on_rows) {
                    out.extend(self.show_convo(id));
                }
            }
            KeyCode::Tab if home && group_heading.is_some() => {
                let name = group_heading.clone().unwrap_or_default();
                if !self.folded_groups.remove(&name) {
                    self.folded_groups.insert(name);
                }
            }
            KeyCode::Tab => match (&heading, &session) {
                (Some(g), _) if home => {
                    if !self.collapsed.remove(g) {
                        self.collapsed.insert(g.clone());
                    }
                }
                (_, Some(s)) if s.group == Group::Global => {
                    self.flash("global sessions have no git")
                }
                (_, Some(s)) => {
                    self.screen = Screen::Home;
                    self.git = Some(GitView::new(s.id));
                    self.git_detail = None;
                    out.push(Effect::LoadGit(s.id));
                }
                _ => {}
            },
            KeyCode::Char('g') => self.pending_g = true,
            KeyCode::Char('G') => self.jump(true),
            KeyCode::Char(c @ '1'..='9') => {
                if let Some((screen, _)) = TABS.get(c as usize - '1' as usize) {
                    self.screen = *screen;
                    self.unfocus();
                }
            }
            KeyCode::Char('q') => {
                self.flash(format!("press {} to quit", keys::label(Action::Quit)))
            }
            KeyCode::Esc => self.filter = None,
            _ => {}
        }
        self.sync_selection();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Project;
    use crate::status::Activity;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ch(c: char) -> KeyEvent {
        key(KeyCode::Char(c))
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn sess(name: &str, group: Group) -> Session {
        Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group,
            branch: Some(format!("b/{name}")),
            base: Some("origin/main".into()),
            worktree: None,
            created_at: 0,
            paused: false,
        }
    }

    fn proj(p: &str) -> Group {
        Group::Project(PathBuf::from(p))
    }

    fn app() -> App {
        let mut g = sess("confluence", Group::Global);
        g.branch = None;
        let state = State {
            groups: vec![],
            projects: vec![Project::new("/r/consultation"), Project::new("/r/empty")],
            sessions: vec![
                g,
                sess("vet partner", proj("/r/consultation")),
                sess("squad clone", proj("/r/consultation")),
            ],
        };
        App::new(state, "/h/code/app".into(), "/h".into())
    }

    fn id(a: &App, name: &str) -> Uuid {
        a.state.sessions.iter().find(|s| s.name == name).unwrap().id
    }

    fn select(a: &mut App, name: &str) {
        a.selection = Some(Selection::Session(id(a, name)));
        a.sync_selection();
    }

    fn type_text(a: &mut App, text: &str) {
        for c in text.chars() {
            a.on_key(ch(c));
        }
    }

    fn selected_name(a: &App) -> Option<String> {
        a.selected_session().map(|s| s.name.clone())
    }

    #[test]
    fn starts_on_first_session_and_moves() {
        let mut a = app();
        assert_eq!(selected_name(&a).as_deref(), Some("confluence"));
        a.on_key(key(KeyCode::Down));
        a.on_key(ch('j'));
        assert_eq!(selected_name(&a).as_deref(), Some("vet partner"));
        a.on_key(ch('k'));
        a.on_key(key(KeyCode::Up));
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        assert_eq!(a.selection, Some(Selection::Heading(Group::Global)));
    }

    #[test]
    fn starts_on_first_heading_without_sessions() {
        let state = State {
            groups: vec![],
            projects: vec![Project::new("/r/empty")],
            sessions: vec![],
        };
        let a = App::new(state, "/h".into(), "/h".into());
        assert_eq!(a.selection, Some(Selection::Heading(proj("/r/empty"))));
    }

    #[test]
    fn n_on_project_session_targets_project() {
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(ch('n'));
        assert!(
            matches!(&a.dialog, Some(Dialog::NewSession { group, .. }) if *group == proj("/r/consultation"))
        );
    }

    #[test]
    fn n_on_project_heading_targets_project() {
        let mut a = app();
        a.selection = Some(Selection::Heading(proj("/r/empty")));
        a.on_key(ch('n'));
        assert!(
            matches!(&a.dialog, Some(Dialog::NewSession { group, .. }) if *group == proj("/r/empty"))
        );
    }

    #[test]
    fn n_elsewhere_targets_global() {
        let mut a = app();
        select(&mut a, "confluence");
        a.on_key(ch('n'));
        assert!(matches!(
            &a.dialog,
            Some(Dialog::NewSession {
                group: Group::Global,
                ..
            })
        ));
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(ch('3'));
        a.on_key(ch('n'));
        assert!(matches!(
            &a.dialog,
            Some(Dialog::NewSession {
                group: Group::Global,
                ..
            })
        ));
        let mut a = App::new(State::default(), "/x".into(), "/h".into());
        a.on_key(ch('n'));
        assert!(matches!(
            &a.dialog,
            Some(Dialog::NewSession {
                group: Group::Global,
                ..
            })
        ));
    }

    #[test]
    fn new_session_enter_creates_and_empty_does_nothing() {
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(ch('n'));
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        type_text(&mut a, "   ");
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        assert!(a.dialog.is_some());
        type_text(&mut a, "q fix ");
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::Create {
                group: proj("/r/consultation"),
                name: "q fix".into(),
                in_place: false,
                todo: None,
            }]
        );
        assert!(a.dialog.is_none());
    }

    #[test]
    fn tab_toggles_in_place_for_project_sessions_only() {
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(ch('n'));
        type_text(&mut a, "main work");
        a.on_key(key(KeyCode::Tab));
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::Create {
                group: proj("/r/consultation"),
                name: "main work".into(),
                in_place: true,
                todo: None,
            }]
        );
        a.dialog = Some(Dialog::NewSession {
            group: Group::Global,
            input: LineInput::new("g"),
            in_place: false,
            todo: None,
        });
        a.on_key(key(KeyCode::Tab));
        assert!(matches!(
            a.dialog,
            Some(Dialog::NewSession {
                in_place: false,
                ..
            })
        ));
    }

    fn picker_app() -> App {
        let mut a = app();
        a.repos = vec![
            "/h/x/koketang".into(),
            "/h/code/app".into(),
            "/r/consultation".into(),
        ];
        a
    }

    fn add_input(a: &App) -> String {
        match &a.dialog {
            Some(Dialog::AddProject { input, .. }) => input.text.clone(),
            _ => panic!("no add project dialog"),
        }
    }

    #[test]
    fn a_opens_empty_picker_and_rescans() {
        let mut a = picker_app();
        assert_eq!(a.on_key(ch('A')), [Effect::ScanRepos]);
        assert_eq!(add_input(&a), "");
        let paths: Vec<_> = a.picker_matches("").into_iter().map(|m| m.path).collect();
        assert_eq!(paths, ["~/code/app", "~/x/koketang", "/r/consultation"]);
    }

    #[test]
    fn picker_marks_added_projects() {
        let a = picker_app();
        let m = a.picker_matches("consul");
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].path, "/r/consultation");
        assert!(m[0].added);
        assert!(!a.picker_matches("koke")[0].added);
    }

    #[test]
    fn enter_on_an_added_project_jumps_to_it() {
        let mut a = picker_app();
        a.on_key(ch('A'));
        type_text(&mut a, "consul");
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject("/r/consultation".into(), None)]
        );
    }

    #[test]
    fn add_project_enter_adds_highlight() {
        let mut a = picker_app();
        a.on_key(ch('A'));
        a.on_key(key(KeyCode::Down));
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject("/h/x/koketang".into(), None)]
        );
        let mut a = picker_app();
        a.on_key(ch('A'));
        a.on_key(ctrl('n'));
        a.on_key(ctrl('p'));
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject("/h/code/app".into(), None)]
        );
        let mut a = picker_app();
        a.on_key(ch('A'));
        type_text(&mut a, "koke");
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject("/h/x/koketang".into(), None)]
        );
    }

    #[test]
    fn add_project_moves_with_ctrl_j_and_k() {
        let mut a = picker_app();
        a.on_key(ch('A'));
        a.on_key(ctrl('j'));
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject("/h/x/koketang".into(), None)]
        );
        let mut a = picker_app();
        a.on_key(ch('A'));
        a.on_key(ctrl('j'));
        a.on_key(ctrl('k'));
        assert_eq!(add_input(&a), "");
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject("/h/code/app".into(), None)]
        );
    }

    #[test]
    fn add_project_tab_copies_highlight() {
        let mut a = picker_app();
        a.on_key(ch('A'));
        type_text(&mut a, "koke");
        a.on_key(key(KeyCode::Tab));
        assert_eq!(add_input(&a), "~/x/koketang");
    }

    #[test]
    fn add_project_falls_back_to_typed_path() {
        let mut a = app();
        a.on_key(ch('A'));
        type_text(&mut a, "~/new/thing");
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject("/h/new/thing".into(), None)]
        );
    }

    #[test]
    fn an_existing_typed_path_beats_fuzzy_matches() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".dotfiles")).unwrap();
        std::fs::create_dir_all(d.path().join("x.dotnet")).unwrap();
        let mut a = App::new(State::default(), d.path().into(), d.path().into());
        a.repos = vec![d.path().join("x.dotnet")];
        a.on_key(ch('A'));
        type_text(&mut a, "~/.dot");
        a.on_key(key(KeyCode::Tab));
        assert_eq!(add_input(&a), "~/.dotfiles/");
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::AddProject(d.path().join(".dotfiles/"), None)]
        );
    }

    #[test]
    fn add_project_tab_completes() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("koketang")).unwrap();
        let mut a = App::new(State::default(), d.path().into(), d.path().into());
        a.on_key(ch('A'));
        type_text(&mut a, "~/kok");
        a.on_key(key(KeyCode::Tab));
        assert_eq!(add_input(&a), "~/koketang/");
    }

    #[test]
    fn rename_prefills_and_saves() {
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(ch('r'));
        assert!(
            matches!(&a.dialog, Some(Dialog::Rename { input, .. }) if input.text == "vet partner")
        );
        a.on_key(ctrl('u'));
        type_text(&mut a, "referrals");
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Save]);
        assert_eq!(selected_name(&a).as_deref(), Some("referrals"));
    }

    #[test]
    fn alt_arrows_reorder_and_shift_j_k_no_longer_do() {
        let alt = |code| KeyEvent::new(code, KeyModifiers::ALT);
        let mut a = app();
        select(&mut a, "squad clone");
        let order =
            |a: &App| -> Vec<String> { a.state.sessions.iter().map(|s| s.name.clone()).collect() };
        let before = order(&a);
        assert!(a.on_key(ch('K')).is_empty());
        assert!(a.on_key(ch('J')).is_empty());
        assert_eq!(order(&a), before);
        assert_eq!(a.on_key(alt(KeyCode::Up)), [Effect::Save]);
        assert_eq!(order(&a), ["confluence", "squad clone", "vet partner"]);
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        a.selection = Some(Selection::Heading(proj("/r/empty")));
        assert_eq!(a.on_key(alt(KeyCode::Up)), [Effect::Save]);
        assert_eq!(a.state.projects[0].path, PathBuf::from("/r/empty"));
        assert_eq!(a.on_key(alt(KeyCode::Down)), [Effect::Save]);
        assert_eq!(a.state.projects[1].path, PathBuf::from("/r/empty"));
    }

    #[test]
    fn alt_j_and_k_reorder_like_shift() {
        let alt = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        let mut a = app();
        select(&mut a, "squad clone");
        assert_eq!(a.on_key(alt('k')), [Effect::Save]);
        let names: Vec<_> = a.state.sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["confluence", "squad clone", "vet partner"]);
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        a.selection = Some(Selection::Heading(proj("/r/empty")));
        assert_eq!(a.on_key(alt('k')), [Effect::Save]);
        assert_eq!(a.state.projects[0].path, PathBuf::from("/r/empty"));
        assert_eq!(a.on_key(alt('j')), [Effect::Save]);
        assert_eq!(a.state.projects[1].path, PathBuf::from("/r/empty"));
    }

    #[test]
    fn l_attaches_like_enter() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        assert_eq!(a.on_key(ch('l')), [Effect::Attach(v)]);
        assert_eq!(a.screen, Screen::Home);
    }

    #[test]
    fn enter_on_running_attaches() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Attach(v)]);
    }

    #[test]
    fn enter_on_paused_resumes_then_attaches() {
        let mut a = app();
        let v = id(&a, "vet partner");
        a.state.session_mut(v).unwrap().paused = true;
        select(&mut a, "vet partner");
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::Resume(v), Effect::Attach(v)]
        );
    }

    #[test]
    fn h_and_l_on_a_heading_collapse_expand_then_open_its_todos() {
        let mut a = app();
        a.selection = Some(Selection::Heading(proj("/r/consultation")));
        assert!(a.on_key(ch('h')).is_empty());
        assert!(a.collapsed.contains(&proj("/r/consultation")));
        assert!(a.on_key(ch('l')).is_empty());
        assert!(!a.collapsed.contains(&proj("/r/consultation")));
        assert!(a.todo_view.is_none());
        a.on_key(ch('l'));
        assert_eq!(
            a.todo_view.as_ref().map(|v| &v.group),
            Some(&proj("/r/consultation"))
        );
    }

    #[test]
    fn tab_on_heading_toggles_collapse() {
        let mut a = app();
        a.selection = Some(Selection::Heading(proj("/r/consultation")));
        assert!(a.on_key(key(KeyCode::Tab)).is_empty());
        assert!(a.collapsed.contains(&proj("/r/consultation")));
        a.on_key(key(KeyCode::Tab));
        assert!(!a.collapsed.contains(&proj("/r/consultation")));
        assert!(a.todo_view.is_none());
    }

    #[test]
    fn h_on_a_session_goes_to_its_project_then_collapses_it() {
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(ch('h'));
        assert_eq!(
            a.selection,
            Some(Selection::Heading(proj("/r/consultation")))
        );
        assert!(a.collapsed.is_empty());
        a.on_key(ch('h'));
        assert!(a.collapsed.contains(&proj("/r/consultation")));
    }

    #[test]
    fn shift_tab_on_a_session_collapses_every_group() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(key(KeyCode::BackTab));
        for g in [Group::Global, proj("/r/consultation"), proj("/r/empty")] {
            assert!(a.collapsed.contains(&g), "{g:?}");
        }
        assert_eq!(
            a.selection,
            Some(Selection::Heading(proj("/r/consultation")))
        );
    }

    #[test]
    fn shift_tab_on_a_heading_expands_all_once_all_are_collapsed() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(key(KeyCode::BackTab));
        a.on_key(key(KeyCode::BackTab));
        assert!(a.collapsed.is_empty());
        assert_eq!(
            a.selection,
            Some(Selection::Heading(proj("/r/consultation")))
        );
        a.on_key(key(KeyCode::Tab));
        a.on_key(key(KeyCode::BackTab));
        assert_eq!(a.collapsed.len(), 3);
    }

    #[test]
    fn tab_on_session_opens_git_without_folding() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        assert_eq!(a.on_key(key(KeyCode::Tab)), [Effect::LoadGit(v)]);
        assert!(!a.collapsed.contains(&proj("/r/consultation")));
        assert_eq!(selected_name(&a).as_deref(), Some("vet partner"));
    }

    #[test]
    fn gg_and_capital_g_jump_to_the_ends_of_the_list() {
        let mut a = app();
        select(&mut a, "vet partner");
        let rows = a.visible_rows().len();
        assert!(a.on_key(ch('G')).is_empty());
        assert_eq!(a.selected_index(), Some(rows - 1));
        assert!(a.on_key(ch('g')).is_empty());
        assert!(a.git.is_none());
        assert_eq!(a.selected_index(), Some(rows - 1));
        a.on_key(ch('g'));
        assert_eq!(a.selected_index(), Some(0));
        a.on_key(ch('G'));
        a.on_key(ch('g'));
        a.on_key(ch('k'));
        assert_eq!(a.selected_index(), Some(rows - 1));
        a.on_key(ch('g'));
        assert_eq!(a.selected_index(), Some(rows - 1));
    }

    #[test]
    fn enter_on_heading_does_nothing() {
        let mut a = app();
        a.selection = Some(Selection::Heading(proj("/r/consultation")));
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        assert!(a.collapsed.is_empty());
    }

    #[test]
    fn p_toggles_pause() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        assert_eq!(a.on_key(ch('p')), [Effect::Pause(v)]);
        a.state.session_mut(v).unwrap().paused = true;
        assert_eq!(a.on_key(ch('p')), [Effect::Resume(v)]);
    }

    #[test]
    fn s_and_v_on_sessions() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        assert_eq!(a.on_key(ch('s')), [Effect::Shell(v)]);
        assert_eq!(a.on_key(ch('v')), [Effect::Diff(v)]);
        a.state.session_mut(v).unwrap().paused = true;
        assert_eq!(a.on_key(ch('s')), [Effect::Resume(v), Effect::Shell(v)]);
    }

    #[test]
    fn v_on_global_flashes() {
        let mut a = app();
        select(&mut a, "confluence");
        assert!(a.on_key(ch('v')).is_empty());
        assert_eq!(
            a.message.as_ref().unwrap().0,
            "global sessions have no diff"
        );
    }

    #[test]
    fn x_on_session_confirms_kill() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        assert!(a.on_key(ctrl('d')).is_empty());
        assert_eq!(a.on_key(ch('x')), [Effect::PrepareKill(v)]);
        a.open_kill_confirm(v, KillPlan::default());
        assert!(a.on_key(ch('n')).is_empty());
        assert!(a.dialog.is_none());
        a.open_kill_confirm(v, KillPlan::default());
        assert!(a.on_key(key(KeyCode::Esc)).is_empty());
        a.open_kill_confirm(v, KillPlan::default());
        assert_eq!(a.on_key(ch('y')), [Effect::Kill(v)]);
        a.open_kill_confirm(v, KillPlan::default());
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Kill(v)]);
        assert!(a.dialog.is_none());
    }

    #[test]
    fn shift_d_on_a_project_with_sessions_flashes() {
        let mut a = app();
        a.selection = Some(Selection::Heading(proj("/r/consultation")));
        assert!(a.on_key(ch('D')).is_empty());
        assert_eq!(
            a.message.as_ref().unwrap().0,
            "project has sessions, kill them with x first"
        );
        select(&mut a, "vet partner");
        a.message = None;
        assert!(a.on_key(ch('D')).is_empty());
        assert!(a.message.is_some());
        assert_eq!(a.state.projects.len(), 2);
        select(&mut a, "confluence");
        assert!(a.on_key(ch('D')).is_empty());
        assert_eq!(
            a.message.as_ref().unwrap().0,
            "global sessions aren't a project"
        );
    }

    #[test]
    fn shift_d_on_empty_project_removes_and_saves() {
        let mut a = app();
        a.selection = Some(Selection::Heading(proj("/r/empty")));
        assert_eq!(a.on_key(ch('D')), [Effect::Save]);
        assert_eq!(a.state.projects.len(), 1);
        assert!(a.selection.is_some());
    }

    #[test]
    fn ctrl_j_and_k_move_through_matches_while_typing() {
        let mut a = app();
        a.on_key(ch('/'));
        type_text(&mut a, "e");
        let start = a.selected_index().unwrap();
        a.on_key(ctrl('j'));
        assert_eq!(a.selected_index(), Some(start + 1));
        assert!(a.filter_editing);
        assert_eq!(a.filter_text(), "e");
        a.on_key(ctrl('k'));
        a.on_key(ctrl('k'));
        a.on_key(ctrl('k'));
        assert_eq!(a.selected_index(), Some(0));
        assert!(!a.tabs_focused);
        assert!(a.filter_editing);
    }

    #[test]
    fn filter_typing_enter_and_esc() {
        let mut a = app();
        a.on_key(ch('/'));
        type_text(&mut a, "squad");
        assert_eq!(a.filter.as_ref().unwrap().text, "squad");
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        a.on_key(key(KeyCode::Enter));
        assert!(!a.filter_editing);
        assert_eq!(a.filter.as_ref().unwrap().text, "squad");
        a.on_key(ch('j'));
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        a.on_key(key(KeyCode::Esc));
        assert!(a.filter.is_none());
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
    }

    #[test]
    fn q_inside_filter_is_text() {
        let mut a = app();
        a.on_key(ch('/'));
        assert!(a.on_key(ch('q')).is_empty());
        assert_eq!(a.filter.as_ref().unwrap().text, "q");
        a.on_key(key(KeyCode::Esc));
        assert_eq!(a.on_key(ch('Q')), [Effect::Quit]);
    }

    #[test]
    fn q_inside_dialog_is_text() {
        let mut a = app();
        a.on_key(ch('n'));
        assert!(a.on_key(ch('q')).is_empty());
        assert!(matches!(&a.dialog, Some(Dialog::NewSession { input, .. }) if input.text == "q"));
    }

    #[test]
    fn selection_survives_filter() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(ch('/'));
        type_text(&mut a, "clone");
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        a.on_key(key(KeyCode::Esc));
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
    }

    #[test]
    fn removed_selection_falls_back_to_same_index() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.state.remove_session(v);
        a.sync_selection();
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        let s = id(&a, "squad clone");
        a.state.remove_session(s);
        a.sync_selection();
        assert_eq!(a.selection, Some(Selection::Heading(proj("/r/empty"))));
    }

    #[test]
    fn k_at_the_top_focuses_the_tabs() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(ch('h'));
        assert_eq!(a.screen, Screen::Home);
        assert!(!a.tabs_focused);
        for _ in 0..10 {
            a.on_key(ch('k'));
        }
        assert!(a.tabs_focused);
        a.on_key(ch('l'));
        assert_eq!(a.screen, Screen::Dashboard);
        assert!(a.tabs_focused);
        a.on_key(ch('l'));
        assert_eq!(a.screen, Screen::Sessions);
        a.on_key(ch('l'));
        assert_eq!(a.screen, Screen::Home);
        a.on_key(ch('h'));
        assert_eq!(a.screen, Screen::Sessions);
        a.on_key(ch('h'));
        a.on_key(ch('h'));
        assert_eq!(a.screen, Screen::Home);
        a.on_key(ch('j'));
        assert!(!a.tabs_focused);
        assert_eq!(a.selected_index(), Some(0));
        a.on_key(key(KeyCode::Up));
        assert!(a.tabs_focused);
        a.on_key(key(KeyCode::Down));
        assert!(!a.tabs_focused);
        a.on_key(ch('k'));
        a.on_key(key(KeyCode::Enter));
        assert!(!a.tabs_focused);
    }

    #[test]
    fn tab_on_the_tabs_switches_tabs_without_folding() {
        let mut a = app();
        select(&mut a, "confluence");
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        assert!(a.tabs_focused);
        let before = a.visible_rows().len();
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.screen, Screen::Dashboard);
        assert!(a.tabs_focused);
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.screen, Screen::Sessions);
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.screen, Screen::Home);
        a.on_key(ch('1'));
        assert_eq!(a.visible_rows().len(), before);
    }

    fn to_header(a: &mut App) {
        a.on_key(ch('3'));
        for _ in 0..20 {
            if a.header.is_some() {
                return;
            }
            a.on_key(ch('k'));
        }
        panic!("never reached the header");
    }

    #[test]
    fn the_header_sits_between_the_sub_tabs_and_the_rows() {
        let mut a = app();
        to_header(&mut a);
        assert_eq!(a.header, Some(Col::Status));
        assert!(!a.tabs_focused && !a.subtabs_focused);
        a.on_key(ch('k'));
        assert!(a.subtabs_focused);
        assert_eq!(a.header, None);
        a.on_key(ch('k'));
        assert!(a.tabs_focused && !a.subtabs_focused);
        a.on_key(ch('j'));
        assert!(a.subtabs_focused && !a.tabs_focused);
        a.on_key(ch('j'));
        assert_eq!(a.header, Some(Col::Status));
        assert!(!a.subtabs_focused);
        a.on_key(key(KeyCode::Down));
        assert_eq!(a.header, None);
        assert_eq!(a.selected_index(), Some(0));
        a.on_key(key(KeyCode::Up));
        assert_eq!(a.header, Some(Col::Status));
        a.on_key(ch('1'));
        assert_eq!(a.header, None);
    }

    #[test]
    fn header_columns_move_with_h_l_and_sort_with_enter() {
        let mut a = app();
        to_header(&mut a);
        a.on_key(ch('l'));
        assert_eq!(a.header, Some(Col::Name));
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(
            a.sort,
            Sort {
                col: Col::Name,
                desc: false
            }
        );
        a.on_key(key(KeyCode::Enter));
        assert_eq!(
            a.sort,
            Sort {
                col: Col::Name,
                desc: true
            }
        );
        a.on_key(key(KeyCode::Left));
        a.on_key(ch('h'));
        assert_eq!(a.header, Some(Col::Status));
        assert_eq!(a.screen, Screen::Sessions);
        assert!(a.on_key(ch('x')).is_empty());
        assert!(a.dialog.is_none());
    }

    #[test]
    fn digits_jump_to_a_tab_from_anywhere() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(ch('3'));
        assert_eq!(a.screen, Screen::Sessions);
        assert_eq!(a.view, View::Live);
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        a.on_key(ch('4'));
        assert_eq!(a.screen, Screen::Sessions);
        a.on_key(ch('1'));
        assert_eq!(a.screen, Screen::Home);
        a.on_key(ch('d'));
        assert_eq!(a.screen, Screen::Home);
    }

    #[test]
    fn enter_on_tabs_does_not_attach() {
        let mut a = app();
        select(&mut a, "confluence");
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        assert!(a.tabs_focused);
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
    }

    #[test]
    fn dashboard_from_heading_selects_a_session() {
        let mut a = app();
        a.on_key(ch('3'));
        assert!(a.selected_session().is_some());
    }

    #[test]
    fn dashboard_moves_in_sorted_order() {
        let mut a = app();
        let sq = id(&a, "squad clone");
        a.statuses.insert(
            sq,
            Status {
                activity: Activity::Waiting,
                at: 1,
                detail: None,
                pending_tool: None,
                last_message: None,
                prompted: true,
                resume_id: None,
                conversations: vec![],
            },
        );
        to_header(&mut a);
        a.on_key(ch('j'));
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
        a.on_key(ch('j'));
        assert_eq!(selected_name(&a).as_deref(), Some("confluence"));
    }

    #[test]
    fn help_opens_and_any_key_closes() {
        let mut a = app();
        a.on_key(ch('?'));
        assert_eq!(a.dialog, Some(Dialog::Help));
        assert!(a.on_key(ch('q')).is_empty());
        assert!(a.dialog.is_none());
    }

    #[test]
    fn esc_closes_dialogs() {
        let mut a = app();
        for k in ['n', 'A'] {
            a.on_key(ch(k));
            assert!(a.dialog.is_some());
            a.on_key(key(KeyCode::Esc));
            assert!(a.dialog.is_none());
        }
    }

    #[test]
    fn quit_keys() {
        let mut a = app();
        assert_eq!(a.on_key(ch('Q')), [Effect::Quit]);
        assert_eq!(a.on_key(ctrl('c')), [Effect::Quit]);
    }

    #[test]
    fn busy_session_ignores_kill_and_pause() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.creating.insert(v);
        assert!(a.on_key(ch('x')).is_empty());
        assert!(a.on_key(ch('p')).is_empty());
        assert_eq!(
            a.message.as_ref().unwrap().0,
            "still busy, try again in a moment"
        );
    }

    #[test]
    fn shift_q_quits_and_plain_q_does_not() {
        let mut a = app();
        assert!(a.on_key(ch('q')).is_empty());
        assert!(a.message.as_ref().unwrap().0.contains("Q"));
        assert_eq!(a.on_key(ch('Q')), [Effect::Quit]);
    }

    #[test]
    fn shift_q_quits_from_the_git_view() {
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.on_key(ch('Q')), [Effect::Quit]);
    }

    #[test]
    fn q_waits_for_busy_sessions_but_ctrl_c_quits() {
        let mut a = app();
        let v = id(&a, "vet partner");
        a.creating.insert(v);
        assert!(a.on_key(ch('Q')).is_empty());
        assert_eq!(
            a.message.as_ref().unwrap().0,
            "sessions are still starting or stopping"
        );
        assert_eq!(a.on_key(ctrl('c')), [Effect::Quit]);
    }

    #[test]
    fn ctrl_q_goes_back_to_the_last_session() {
        let mut a = app();
        assert!(a.on_key(ctrl('q')).is_empty());
        assert!(a.message.is_some());
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.on_key(key(KeyCode::Enter));
        select(&mut a, "squad clone");
        a.on_key(ch('3'));
        assert_eq!(a.on_key(ctrl('q')), [Effect::Attach(v)]);
        assert_eq!(selected_name(&a).as_deref(), Some("vet partner"));
    }

    #[test]
    fn ctrl_q_returns_to_the_shell_when_that_was_last() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.on_key(ch('s'));
        select(&mut a, "squad clone");
        assert_eq!(a.on_key(ctrl('q')), [Effect::Shell(v)]);
        let i = a.state.sessions.iter().position(|s| s.id == v).unwrap();
        a.state.sessions[i].paused = true;
        assert_eq!(a.on_key(ctrl('q')), [Effect::Resume(v), Effect::Shell(v)]);
    }

    #[test]
    fn ctrl_q_forgets_a_killed_session() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.on_key(key(KeyCode::Enter));
        a.forget(v);
        assert!(a.on_key(ctrl('q')).is_empty());
    }

    #[test]
    fn forget_drops_cached_data() {
        let mut a = app();
        let v = id(&a, "vet partner");
        a.stats.insert(v, (1, 0));
        a.prs.insert(v, "#1".into());
        a.previews.insert(v, "x".into());
        a.costs.insert(v, 1.5);
        a.usage.insert(
            v,
            crate::usage::Usage {
                model: None,
                context_pct: None,
                five_hour: None,
                seven_day: None,
                at: 0,
            },
        );
        a.forget(v);
        assert!(a.state.session(v).is_none());
        assert!(a.stats.is_empty() && a.prs.is_empty() && a.previews.is_empty());
        assert!(a.costs.is_empty() && a.usage.is_empty());
    }

    #[test]
    fn animating_only_while_something_moves() {
        let mut a = app();
        assert!(!a.animating());
        a.animations = true;
        assert!(a.animating());
        a.frame = INTRO_FRAMES;
        assert!(!a.animating());
        a.scanning = true;
        assert!(a.animating());
        a.scanning = false;
        let v = id(&a, "vet partner");
        a.creating.insert(v);
        assert!(a.animating());
        a.creating.clear();
        a.statuses.insert(
            v,
            Status {
                activity: Activity::Running,
                at: 1,
                detail: None,
                pending_tool: None,
                last_message: None,
                prompted: true,
                resume_id: None,
                conversations: vec![],
            },
        );
        assert!(a.animating());
        a.animations = false;
        assert!(!a.animating());
    }

    #[test]
    fn opening_the_picker_marks_scanning() {
        let mut a = app();
        a.on_key(ch('A'));
        assert!(a.scanning);
    }

    fn git_fixture() -> crate::git::GitStatus {
        use crate::git::{Change, Commit, GitStatus};
        let c = |h: &str, ahead| Commit {
            hash: h.into(),
            subject: format!("s {h}"),
            ahead,
        };
        GitStatus {
            branch: "b".into(),
            base: "origin/main".into(),
            ahead: 2,
            untracked: vec![],
            changes: vec![Change {
                code: "M".into(),
                path: "README".into(),
            }],
            commits: vec![c("a1", true), c("a2", true), c("b1", false)],
        }
    }

    #[test]
    fn tab_opens_git_for_project_sessions_only() {
        let mut a = app();
        select(&mut a, "confluence");
        assert!(a.on_key(key(KeyCode::Tab)).is_empty());
        assert!(a.git.is_none());
        assert!(a.message.as_ref().unwrap().0.contains("no git"));
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        assert_eq!(a.on_key(key(KeyCode::Tab)), [Effect::LoadGit(v)]);
        assert_eq!(a.git.as_ref().map(|g| g.id), Some(v));
        a.on_key(ch('h'));
        assert!(a.git.is_none());
        a.on_key(ch('3'));
        select(&mut a, "vet partner");
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.screen, Screen::Home);
        assert!(a.git.is_some());
    }

    #[test]
    fn git_view_moves_folds_scrolls_and_opens() {
        use crate::git::Item;
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.on_key(key(KeyCode::Tab));
        a.git_status.insert(v, git_fixture());
        let commit = |h: &str| Item::Commit(h.into());
        assert_eq!(a.git_loaded(v), [Effect::GitDetail(v, commit("a1"))]);
        assert!(a.git_loaded(v).is_empty());
        assert_eq!(a.on_key(ch('j')), [Effect::GitDetail(v, commit("a2"))]);
        assert_eq!(a.on_key(ch('j')), [Effect::GitDetail(v, commit("b1"))]);
        assert!(a.on_key(ch('j')).is_empty());
        assert_eq!(selected_name(&a).as_deref(), Some("vet partner"));
        a.on_key(ch('J'));
        assert_eq!(a.git.as_ref().unwrap().scroll, 3);
        a.on_key(ch('K'));
        assert_eq!(a.git.as_ref().unwrap().scroll, 0);
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::GitPager(v, commit("b1"))]
        );
        a.on_key(ch('g'));
        a.on_key(ch('g'));
        let at = |a: &App| a.git_rows()[a.git.as_ref().unwrap().cursor].clone();
        assert!(matches!(
            at(&a),
            GitRow::Heading(crate::git_view::Section::Changes, _)
        ));
        assert_eq!(a.on_key(ch('G')), [Effect::GitDetail(v, commit("b1"))]);
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        a.on_key(key(KeyCode::Tab));
        assert!(
            a.git
                .as_ref()
                .unwrap()
                .collapsed
                .contains(&crate::git_view::Section::Commits)
        );
        assert_eq!(
            a.on_key(ch('k')),
            [Effect::GitDetail(v, Item::Change("README".into()))]
        );
    }

    #[test]
    fn h_in_the_git_view_goes_back_and_q_does_not() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.on_key(key(KeyCode::Tab));
        a.git_status.insert(v, git_fixture());
        a.git_loaded(v);
        a.on_key(ch('q'));
        a.on_key(key(KeyCode::Esc));
        assert!(a.git.is_some());
        assert!(a.on_key(ch('h')).is_empty());
        assert!(a.git.is_none());
        assert!(a.git_detail.is_none());
    }

    fn killed(name: &str, at: i64) -> crate::history::Killed {
        crate::history::Killed {
            id: Uuid::new_v4(),
            name: name.into(),
            group: proj("/r/consultation"),
            branch: Some(format!("whisper/el/{name}")),
            branch_kept: false,
            created_at: at - 100,
            killed_at: at,
            cost: Some(1.0),
            conversations: vec![format!("c-{name}")],
        }
    }

    fn history_app() -> (App, Uuid, Uuid) {
        let mut a = app();
        let old = killed("old work", 10);
        let new = killed("new work", 20);
        let ids = (new.id, old.id);
        a.history = vec![old, new];
        to_killed(&mut a);
        (a, ids.0, ids.1)
    }

    fn to_killed(a: &mut App) {
        a.on_key(ch('3'));
        for _ in 0..20 {
            if a.subtabs_focused {
                break;
            }
            a.on_key(ch('k'));
        }
        a.on_key(ch('l'));
        assert_eq!(a.view, View::Killed);
        a.on_key(key(KeyCode::Enter));
        assert!(!a.subtabs_focused);
    }

    #[test]
    fn sub_tabs_switch_between_live_and_killed() {
        let (mut a, new, _) = history_app();
        assert_eq!(a.selection, Some(Selection::Killed(new)));
        a.on_key(ch('k'));
        assert_eq!(a.header, Some(Col::Killed));
        a.on_key(ch('k'));
        assert!(a.subtabs_focused);
        a.on_key(ch('h'));
        assert_eq!(a.view, View::Live);
        assert!(a.subtabs_focused);
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.view, View::Killed);
        a.on_key(key(KeyCode::Left));
        assert_eq!(a.view, View::Live);
        a.on_key(key(KeyCode::Enter));
        assert!(!a.subtabs_focused && a.header.is_none());
        assert!(a.selected_session().is_some());
        a.on_key(ch('1'));
        a.on_key(ch('3'));
        assert_eq!(a.view, View::Live);
    }

    #[test]
    fn killed_rows_sort_from_their_own_header() {
        let (mut a, new, old) = history_app();
        a.on_key(ch('k'));
        a.on_key(key(KeyCode::Enter));
        assert_eq!(
            a.killed_sort,
            Sort {
                col: Col::Killed,
                desc: true
            }
        );
        assert_eq!(a.sort, Sort::default());
        assert_eq!(a.visible_rows(), [Row::Killed(old), Row::Killed(new)]);
        a.on_key(ch('h'));
        assert_eq!(a.header, Some(Col::Lived));
        for _ in 0..10 {
            a.on_key(ch('h'));
        }
        assert_eq!(a.header, Some(Col::Name));
    }

    #[test]
    fn the_filter_carries_across_live_and_killed() {
        let (mut a, _, old) = history_app();
        a.on_key(ch('/'));
        type_text(&mut a, "old");
        a.on_key(key(KeyCode::Enter));
        assert_eq!(a.visible_rows(), [Row::Killed(old)]);
        a.view = View::Live;
        a.sync_selection();
        assert!(a.visible_rows().is_empty());
    }

    #[test]
    fn x_on_a_killed_row_asks_to_type_delete() {
        let (mut a, new, _) = history_app();
        assert!(a.on_key(ch('x')).is_empty());
        assert!(matches!(&a.dialog, Some(Dialog::DeleteRecord { id, .. }) if *id == new));
        type_text(&mut a, "delet");
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        assert!(a.dialog.is_some());
        type_text(&mut a, "e");
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::DeleteRecord(new)]);
        assert!(a.dialog.is_none());
        a.on_key(ch('x'));
        a.on_key(key(KeyCode::Esc));
        assert!(a.dialog.is_none());
        a.on_key(ch('k'));
        assert!(a.on_key(ch('x')).is_empty());
        assert!(a.dialog.is_none());
    }

    #[test]
    fn dropping_a_record_closes_its_conversation() {
        let (mut a, new, old) = history_app();
        a.on_key(key(KeyCode::Tab));
        a.transcripts.insert(new, Ok(vec![]));
        a.drop_record(new);
        assert!(a.killed(new).is_none());
        assert!(a.convo.is_none() && !a.transcripts.contains_key(&new));
        assert_eq!(a.selection, Some(Selection::Killed(old)));
    }

    #[test]
    fn shift_tab_does_not_switch_tabs() {
        let (mut a, _, _) = history_app();
        a.on_key(key(KeyCode::BackTab));
        assert_eq!(a.screen, Screen::Sessions);
        a.on_key(ch('2'));
        a.on_key(key(KeyCode::BackTab));
        assert_eq!(a.screen, Screen::Dashboard);
        a.on_key(ch('1'));
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        a.on_key(ch('k'));
        assert!(a.tabs_focused);
        a.on_key(key(KeyCode::BackTab));
        assert_eq!(a.screen, Screen::Home);
        assert!(a.collapsed.is_empty());
    }

    #[test]
    fn the_dashboard_is_tab_two_and_keeps_the_home_selection() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(ch('2'));
        assert_eq!(a.screen, Screen::Dashboard);
        assert!(a.visible_rows().is_empty());
        assert!(a.on_key(ch('x')).is_empty());
        assert!(a.dialog.is_none());
        a.on_key(ch('k'));
        assert!(a.tabs_focused);
        a.on_key(ch('l'));
        assert_eq!(a.screen, Screen::Sessions);
        a.on_key(ch('1'));
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
    }

    #[test]
    fn enter_on_the_dashboard_attaches_the_longest_waiting_session() {
        let mut a = app();
        a.on_key(ch('2'));
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        set_activity(&mut a, "vet partner", Activity::Waiting);
        set_activity(&mut a, "squad clone", Activity::Waiting);
        let sq = id(&a, "squad clone");
        a.statuses.get_mut(&sq).unwrap().at = 0;
        assert_eq!(a.longest_waiting(), Some((sq, 0)));
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Attach(sq)]);
        assert_eq!(a.last_attached, Some(Effect::Attach(sq)));
    }

    #[test]
    fn x_on_a_live_row_confirms_the_kill() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(ch('3'));
        let s = id(&a, "squad clone");
        assert_eq!(a.on_key(ch('x')), [Effect::PrepareKill(s)]);
    }

    #[test]
    fn history_lists_killed_sessions_newest_first() {
        let (mut a, new, old) = history_app();
        assert_eq!((a.screen, a.view), (Screen::Sessions, View::Killed));
        assert_eq!(a.visible_rows(), [Row::Killed(new), Row::Killed(old)]);
        assert_eq!(a.selection, Some(Selection::Killed(new)));
        assert!(a.selected_session().is_none());
        a.on_key(ch('1'));
        assert!(matches!(a.selection, Some(Selection::Session(_))));
    }

    #[test]
    fn tab_opens_the_conversation_and_tab_goes_back() {
        let (mut a, new, _) = history_app();
        assert_eq!(
            a.on_key(key(KeyCode::Tab)),
            [Effect::LoadTranscript(new, vec!["c-new work".into()])]
        );
        assert_eq!(a.convo, Some(new));
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.convo, None);
        a.on_key(key(KeyCode::Tab));
        a.on_key(ch('q'));
        assert_eq!(a.convo, None);
        a.on_key(key(KeyCode::Tab));
        a.on_key(key(KeyCode::Esc));
        assert_eq!(a.convo, None);
    }

    #[test]
    fn the_conversation_scrolls_and_ignores_enter() {
        let (mut a, new, _) = history_app();
        a.on_key(key(KeyCode::Tab));
        a.convo_max.set(25);
        a.on_key(ch('j'));
        a.on_key(key(KeyCode::Down));
        assert_eq!(a.convo_scroll, 2);
        a.on_key(ch('k'));
        assert_eq!(a.convo_scroll, 1);
        assert_eq!(a.convo, Some(new));
        assert_eq!(a.selection, Some(Selection::Killed(new)));
        a.on_key(ch('J'));
        assert_eq!(a.convo_scroll, 11);
        a.on_key(ch('K'));
        a.on_key(key(KeyCode::Up));
        assert_eq!(a.convo_scroll, 0);
        a.on_key(ch('G'));
        assert_eq!(a.convo_scroll, 25);
        a.on_key(ch('j'));
        a.on_key(ch('J'));
        assert_eq!(a.convo_scroll, 25);
        a.on_key(ch('g'));
        a.on_key(ch('g'));
        assert_eq!(a.convo_scroll, 0);
        a.on_key(ch('K'));
        assert_eq!(a.convo_scroll, 0);
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(a.convo, Some(new));
    }

    #[test]
    fn an_empty_history_keeps_the_home_selection_for_later() {
        let mut a = app();
        select(&mut a, "squad clone");
        a.on_key(ch('3'));
        a.view = View::Killed;
        a.sync_selection();
        a.sync_selection();
        assert_eq!(a.selection, None);
        a.on_key(ch('1'));
        assert_eq!(selected_name(&a).as_deref(), Some("squad clone"));
    }

    #[test]
    fn enter_on_a_history_row_does_nothing() {
        let (mut a, _, _) = history_app();
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(a.convo, None);
    }

    #[test]
    fn history_filters_by_name() {
        let (mut a, _, old) = history_app();
        a.on_key(ch('/'));
        type_text(&mut a, "old");
        assert_eq!(a.visible_rows(), [Row::Killed(old)]);
    }

    fn set_activity(a: &mut App, name: &str, activity: Activity) {
        let v = id(a, name);
        a.statuses.insert(
            v,
            Status {
                activity,
                at: 1,
                detail: None,
                pending_tool: None,
                last_message: None,
                prompted: true,
                resume_id: None,
                conversations: vec![],
            },
        );
    }

    #[test]
    fn capital_r_restarts_an_idle_session() {
        let mut a = app();
        select(&mut a, "vet partner");
        set_activity(&mut a, "vet partner", Activity::Idle);
        let v = id(&a, "vet partner");
        assert_eq!(a.on_key(ch('R')), [Effect::Restart(v)]);
    }

    #[test]
    fn capital_r_asks_twice_when_claude_is_busy() {
        for activity in [Activity::Running, Activity::Waiting] {
            let mut a = app();
            select(&mut a, "vet partner");
            set_activity(&mut a, "vet partner", activity);
            let v = id(&a, "vet partner");
            assert!(a.on_key(ch('R')).is_empty());
            assert!(a.message.as_ref().unwrap().0.contains("press R again"));
            assert_eq!(a.on_key(ch('R')), [Effect::Restart(v)]);
            assert!(a.on_key(ch('R')).is_empty());
            select(&mut a, "squad clone");
            set_activity(&mut a, "squad clone", activity);
            assert!(a.on_key(ch('R')).is_empty());
            select(&mut a, "vet partner");
            assert!(a.on_key(ch('R')).is_empty());
        }
    }

    #[test]
    fn capital_r_resumes_a_paused_session() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        let i = a.state.sessions.iter().position(|s| s.id == v).unwrap();
        a.state.sessions[i].paused = true;
        assert_eq!(a.on_key(ch('R')), [Effect::Resume(v)]);
    }

    #[test]
    fn capital_r_waits_while_a_session_is_starting() {
        let mut a = app();
        select(&mut a, "vet partner");
        let v = id(&a, "vet partner");
        a.creating.insert(v);
        assert!(a.on_key(ch('R')).is_empty());
        assert!(a.message.as_ref().unwrap().0.contains("busy"));
    }

    #[test]
    fn key_release_is_ignored() {
        let mut a = app();
        let mut k = ch('q');
        k.kind = KeyEventKind::Release;
        assert!(a.on_key(k).is_empty());
    }

    fn grouped_app() -> App {
        let mut a = app();
        a.state.add_group("work", None).unwrap();
        a.state
            .set_group(std::path::Path::new("/r/consultation"), Some("work".into()));
        a.sync_selection();
        a
    }

    fn group_names(a: &App) -> Vec<&str> {
        a.state.groups.iter().map(|g| g.name.as_str()).collect()
    }

    #[test]
    fn capital_n_creates_a_group_after_the_current_one_and_selects_it() {
        let mut a = grouped_app();
        a.state.add_group("last", None).unwrap();
        select(&mut a, "vet partner");
        a.on_key(ch('N'));
        assert!(matches!(&a.dialog, Some(Dialog::NewGroup { after: Some(g), .. }) if g == "work"));
        type_text(&mut a, "personal/");
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Save]);
        assert_eq!(group_names(&a), ["work", "personal", "last"]);
        assert_eq!(
            a.selection,
            Some(Selection::ProjectGroup("personal".into()))
        );
    }

    #[test]
    fn a_duplicate_group_name_flashes_and_keeps_the_dialog() {
        let mut a = grouped_app();
        a.on_key(ch('N'));
        type_text(&mut a, "work");
        assert!(a.on_key(key(KeyCode::Enter)).is_empty());
        assert!(matches!(a.dialog, Some(Dialog::NewGroup { .. })));
        assert!(a.message.is_some());
    }

    #[test]
    fn m_without_groups_flashes_and_on_global_refuses() {
        let mut a = app();
        select(&mut a, "vet partner");
        a.on_key(ch('m'));
        assert!(a.dialog.is_none());
        assert!(a.message.as_ref().unwrap().0.contains("make one with N"));
        let mut a = grouped_app();
        select(&mut a, "confluence");
        a.on_key(ch('m'));
        assert!(a.dialog.is_none());
        assert!(a.message.is_some());
    }

    #[test]
    fn m_moves_a_project_into_a_group_and_back_out() {
        let mut a = grouped_app();
        a.folded_groups.insert("work".into());
        a.selection = Some(Selection::Heading(proj("/r/empty")));
        a.sync_selection();
        a.on_key(ch('m'));
        assert_eq!(
            a.group_choices(std::path::Path::new("/r/empty"), ""),
            [Some("work".to_string())]
        );
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Save]);
        assert_eq!(
            a.state.group_of(std::path::Path::new("/r/empty")),
            Some("work")
        );
        assert!(!a.folded_groups.contains("work"));
        assert_eq!(a.selection, Some(Selection::Heading(proj("/r/empty"))));
        a.on_key(ch('m'));
        assert_eq!(
            a.group_choices(std::path::Path::new("/r/empty"), ""),
            [None]
        );
        a.on_key(key(KeyCode::Enter));
        assert_eq!(a.state.group_of(std::path::Path::new("/r/empty")), None);
    }

    #[test]
    fn group_heading_h_l_fold_and_alt_j_k_reorders() {
        let mut a = grouped_app();
        a.state.add_group("other", None).unwrap();
        a.selection = Some(Selection::ProjectGroup("work".into()));
        a.sync_selection();
        a.on_key(ch('h'));
        assert!(a.folded_groups.contains("work"));
        a.on_key(ch('l'));
        assert!(a.folded_groups.is_empty());
        assert_eq!(
            a.on_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT)),
            [Effect::Save]
        );
        assert_eq!(group_names(&a), ["other", "work"]);
    }

    #[test]
    fn r_and_capital_d_on_a_group_heading() {
        let mut a = grouped_app();
        a.state.add_group("spare", None).unwrap();
        a.selection = Some(Selection::ProjectGroup("work".into()));
        a.folded_groups.insert("work".into());
        a.sync_selection();
        a.on_key(ch('D'));
        assert!(
            a.message
                .as_ref()
                .unwrap()
                .0
                .contains("move them out with m")
        );
        a.on_key(ch('r'));
        for _ in 0..4 {
            a.on_key(key(KeyCode::Backspace));
        }
        type_text(&mut a, "job");
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Save]);
        assert_eq!(group_names(&a), ["job", "spare"]);
        assert!(a.folded_groups.contains("job"));
        assert_eq!(
            a.state.group_of(std::path::Path::new("/r/consultation")),
            Some("job")
        );
        a.selection = Some(Selection::ProjectGroup("spare".into()));
        a.sync_selection();
        assert_eq!(a.on_key(ch('D')), [Effect::Save]);
        assert_eq!(group_names(&a), ["job"]);
    }

    #[test]
    fn capital_a_inside_a_group_adds_to_it_and_n_on_a_group_heading_flashes() {
        let mut a = grouped_app();
        select(&mut a, "squad clone");
        a.on_key(ch('A'));
        assert!(
            matches!(&a.dialog, Some(Dialog::AddProject { group: Some(g), .. }) if g == "work")
        );
        a.dialog = None;
        a.selection = Some(Selection::ProjectGroup("work".into()));
        a.sync_selection();
        a.on_key(ch('n'));
        assert!(a.dialog.is_none());
        assert!(a.message.is_some());
    }

    #[test]
    fn h_climbs_from_a_session_to_its_project_then_its_group() {
        let mut a = grouped_app();
        select(&mut a, "squad clone");
        a.on_key(ch('h'));
        a.on_key(ch('h'));
        assert!(a.collapsed.contains(&proj("/r/consultation")));
        a.on_key(ch('h'));
        assert_eq!(a.selection, Some(Selection::ProjectGroup("work".into())));
        a.on_key(ch('h'));
        assert!(a.folded_groups.contains("work"));
    }

    fn alt(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
    }

    fn with_todos(texts: &[&str]) -> App {
        let mut a = app();
        a.todos = texts
            .iter()
            .map(|t| Todo::new(t, proj("/r/consultation"), None, 0))
            .collect();
        select(&mut a, "vet partner");
        a
    }

    fn todos_tab(a: &mut App) {
        a.on_key(ch('h'));
        a.on_key(ch('l'));
    }

    #[test]
    fn l_on_a_project_opens_its_todos_on_the_first_item() {
        let mut a = with_todos(&["fix poller", "dim picker"]);
        todos_tab(&mut a);
        let v = a.todo_view.as_ref().unwrap();
        assert_eq!(v.group, proj("/r/consultation"));
        assert_eq!(
            a.selected_todo().map(|t| t.text.as_str()),
            Some("fix poller")
        );
        a.on_key(ch('j'));
        assert_eq!(
            a.selected_todo().map(|t| t.text.as_str()),
            Some("dim picker")
        );
        a.on_key(key(KeyCode::Tab));
        a.on_key(ch('q'));
        a.on_key(key(KeyCode::Esc));
        assert!(a.todo_view.is_some());
        a.on_key(ch('h'));
        assert!(a.todo_view.is_none());
        assert_eq!(
            a.selection,
            Some(Selection::Heading(proj("/r/consultation")))
        );
    }

    #[test]
    fn l_and_tab_on_a_project_group_only_fold_it() {
        let mut a = with_todos(&[]);
        a.state.groups.push(crate::state::ProjectGroup {
            name: "work".into(),
        });
        a.selection = Some(Selection::ProjectGroup("work".into()));
        a.on_key(key(KeyCode::Tab));
        assert!(a.folded_groups.contains("work"));
        a.on_key(ch('l'));
        assert!(!a.folded_groups.contains("work"));
        a.on_key(ch('l'));
        assert!(a.todo_view.is_none());
    }

    #[test]
    fn enter_on_an_open_todo_starts_a_named_session_that_carries_it() {
        let mut a = with_todos(&["retry list-sessions when the poller races the server\nbody"]);
        let todo = a.todos[0].id;
        todos_tab(&mut a);
        a.on_key(key(KeyCode::Enter));
        match &a.dialog {
            Some(Dialog::NewSession { input, todo: t, .. }) => {
                assert_eq!(input.text, "retry list-sessions when the poller");
                assert_eq!(*t, Some(todo));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            a.on_key(key(KeyCode::Enter)),
            [Effect::Create {
                group: proj("/r/consultation"),
                name: "retry list-sessions when the poller".into(),
                in_place: false,
                todo: Some(todo),
            }]
        );
    }

    #[test]
    fn enter_on_a_started_todo_attaches_its_session() {
        let mut a = with_todos(&["a"]);
        let s = id(&a, "squad clone");
        todo::Op::Start(a.todos[0].id, s).apply(&mut a.todos);
        todos_tab(&mut a);
        assert_eq!(a.on_key(key(KeyCode::Enter)), [Effect::Attach(s)]);
    }

    #[test]
    fn todo_view_edits_toggles_moves_and_deletes() {
        let mut a = with_todos(&["a", "b"]);
        let first = a.todos[0].id;
        todos_tab(&mut a);
        a.on_key(ch('e'));
        assert!(matches!(
            &a.dialog,
            Some(Dialog::Todo { target: TodoTarget::Edit(i), input }) if *i == first && input.text == "a"
        ));
        a.dialog = None;
        assert!(matches!(
            a.on_key(ch('d')).as_slice(),
            [Effect::Todo(todo::Op::ToggleDone(i, _))] if *i == first
        ));
        assert_eq!(a.on_key(alt('j')), [Effect::Todo(todo::Op::Move(first, 1))]);
        a.on_key(ch('x'));
        assert_eq!(a.dialog, Some(Dialog::DeleteTodo(first)));
        assert_eq!(a.on_key(ch('y')), [Effect::Todo(todo::Op::Delete(first))]);
    }

    #[test]
    fn done_is_folded_until_tab_opens_it() {
        let mut a = with_todos(&["a", "b"]);
        todo::Op::ToggleDone(a.todos[1].id, 1).apply(&mut a.todos);
        todos_tab(&mut a);
        assert_eq!(a.todo_rows().len(), 3);
        a.on_key(ch('G'));
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.todo_rows().len(), 4);
        assert!(matches!(
            a.selected_todo_row(),
            Some(TodoRow::Heading(Stage::Done, 1))
        ));
    }

    #[test]
    fn alt_n_captures_into_the_selected_project_from_anywhere() {
        let mut a = with_todos(&[]);
        a.on_key(alt('n'));
        assert_eq!(
            a.dialog,
            Some(Dialog::Todo {
                target: TodoTarget::New {
                    group: proj("/r/consultation")
                },
                input: LineInput::default(),
            })
        );
        type_text(&mut a, "dim picker");
        let out = a.on_key(key(KeyCode::Enter));
        assert!(matches!(
            out.as_slice(),
            [Effect::Todo(todo::Op::Add(t))] if t.text == "dim picker" && t.group == proj("/r/consultation")
        ));
        select(&mut a, "confluence");
        a.on_key(alt('n'));
        assert!(matches!(
            &a.dialog,
            Some(Dialog::Todo {
                target: TodoTarget::New {
                    group: Group::Global
                },
                ..
            })
        ));
    }
}
