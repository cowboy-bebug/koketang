use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::DefaultTerminal;
use ratatui::layout::Rect;
use uuid::Uuid;

use crate::app::{App, Dialog, Effect, Screen, Selection};
use crate::lifecycle::{self, Created, Ctx, KillPlan};
use crate::pr::{self, Forge};
use crate::state::{Group, Session, State};
use crate::status::{self, Status};
use crate::{cost, format, git, picker, rows, ui, usage};

const SCAN_DEPTH: usize = 6;
const SCAN_BUDGET: Duration = Duration::from_secs(3);
const FRAME: Duration = Duration::from_millis(125);
const GIT_REFRESH: Duration = Duration::from_secs(5);
const GIT_LOG: usize = 30;
const TODO_RELOAD: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Statuses,
    Capture,
    Stats,
    Prs,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Timers {
    pub statuses: Option<u64>,
    pub capture: Option<u64>,
    pub stats: Option<u64>,
    pub prs: Option<u64>,
}

const INTERVALS: [(Job, u64); 4] = [
    (Job::Statuses, 250),
    (Job::Capture, 500),
    (Job::Stats, 5_000),
    (Job::Prs, 60_000),
];

impl Timers {
    fn get(&self, job: Job) -> Option<u64> {
        match job {
            Job::Statuses => self.statuses,
            Job::Capture => self.capture,
            Job::Stats => self.stats,
            Job::Prs => self.prs,
        }
    }

    fn set(&mut self, job: Job, at: u64) {
        let slot = match job {
            Job::Statuses => &mut self.statuses,
            Job::Capture => &mut self.capture,
            Job::Stats => &mut self.stats,
            Job::Prs => &mut self.prs,
        };
        *slot = Some(at);
    }
}

pub fn next_due(now_ms: u64, last: &Timers) -> Vec<Job> {
    INTERVALS
        .iter()
        .filter(|(job, every)| match last.get(*job) {
            None => true,
            Some(t) => now_ms < t || now_ms - t >= *every,
        })
        .map(|(job, _)| *job)
        .collect()
}

#[derive(Default)]
struct Snapshot {
    statuses: Option<HashMap<Uuid, Status>>,
    costs: Option<HashMap<Uuid, f64>>,
    spent: Option<f64>,
    usage: Option<HashMap<Uuid, usage::Usage>>,
    live: Option<Vec<String>>,
    preview: Option<(Uuid, String)>,
}

impl Snapshot {
    fn is_empty(&self) -> bool {
        self.statuses.is_none()
            && self.costs.is_none()
            && self.spent.is_none()
            && self.usage.is_none()
            && self.live.is_none()
            && self.preview.is_none()
    }
}

pub enum Msg {
    Transcript(Uuid, Result<Vec<crate::transcript::Entry>, String>),
    Repos(Vec<PathBuf>),
    Git(Uuid, Result<git::GitStatus, String>),
    GitDetail(Uuid, git::Item, String),
    Stats(Uuid, (u32, u32)),
    Pr(Uuid, Option<String>),
    Created(Uuid, Result<Created, String>),
    KillPlan(Uuid, Result<KillPlan, String>),
    Killed(Uuid, Result<KillPlan, String>),
    Paused(Uuid, Result<(), String>),
    Resumed(Uuid, Result<(), String>),
    ProjectAdded(Result<PathBuf, String>, Option<String>),
    Overview(crate::overview::Snapshot),
}

#[derive(Clone)]
struct PollSession {
    id: Uuid,
    tmux_name: String,
    paused: bool,
    repo: Option<PathBuf>,
    worktree: Option<PathBuf>,
    branch: Option<String>,
    base: Option<String>,
}

#[derive(Default)]
struct PollTargets {
    sessions: Vec<PollSession>,
    selected: Option<Uuid>,
    preview: Option<(u16, u16)>,
    resize_epoch: u64,
    attached: bool,
}

fn resize_unless_attached(targets: &Mutex<PollTargets>, resize: impl FnOnce()) -> bool {
    let t = targets.lock().unwrap();
    if t.attached {
        return false;
    }
    resize();
    true
}

fn poll_sessions(state: &State, creating: &HashSet<Uuid>) -> Vec<PollSession> {
    state
        .sessions
        .iter()
        .filter(|s| !creating.contains(&s.id))
        .map(|s| PollSession {
            id: s.id,
            tmux_name: s.tmux_name(),
            paused: s.paused,
            repo: match &s.group {
                Group::Project(p) => Some(p.clone()),
                Group::Global => None,
            },
            worktree: s.worktree.clone(),
            branch: s.branch.clone(),
            base: s.base.clone(),
        })
        .collect()
}

fn poller(
    ctx: Arc<Ctx>,
    targets: Arc<Mutex<PollTargets>>,
    snapshot: Arc<Mutex<Snapshot>>,
    tx: Sender<Msg>,
) {
    let start = Instant::now();
    let mut timers = Timers::default();
    let mut last_capture: Option<(Uuid, String)> = None;
    let mut last_resize: Option<(Uuid, (u16, u16), u64)> = None;
    let stats_busy = Arc::new(AtomicBool::new(false));
    let prs_busy = Arc::new(AtomicBool::new(false));
    let mut forges: HashMap<PathBuf, Option<Forge>> = HashMap::new();
    loop {
        let (sessions, selected, preview, epoch) = {
            let t = targets.lock().unwrap();
            (t.sessions.clone(), t.selected, t.preview, t.resize_epoch)
        };
        let now_ms = start.elapsed().as_millis() as u64;
        let mut due = next_due(now_ms, &timers);
        let selection_changed = last_capture.as_ref().map(|(id, _)| *id) != selected;
        if selection_changed && !due.contains(&Job::Capture) {
            due.push(Job::Capture);
        }
        for job in due {
            timers.set(job, now_ms);
            match job {
                Job::Statuses => {
                    let dir = &ctx.paths.status_dir;
                    let statuses = sessions
                        .iter()
                        .filter_map(|s| Some((s.id, status::read(dir, &s.id.to_string())?)))
                        .collect();
                    let costs = sessions
                        .iter()
                        .filter_map(|s| Some((s.id, cost::total(dir, &s.id.to_string())?)))
                        .collect();
                    let spent = cost::spent(dir);
                    let usage = sessions
                        .iter()
                        .filter_map(|s| Some((s.id, usage::read(dir, &s.id.to_string())?)))
                        .collect();
                    let live = ctx
                        .tmux
                        .live_sessions()
                        .inspect_err(|e| log::warn!("listing tmux sessions: {e:#}"))
                        .ok();
                    let mut snap = snapshot.lock().unwrap();
                    snap.statuses = Some(statuses);
                    snap.costs = Some(costs);
                    snap.spent = Some(spent);
                    snap.usage = Some(usage);
                    if live.is_some() {
                        snap.live = live;
                    }
                }
                Job::Capture => {
                    let target =
                        selected.and_then(|id| sessions.iter().find(|s| s.id == id && !s.paused));
                    let (Some(s), Some(size)) = (target, preview) else {
                        last_capture = selected.map(|id| (id, String::new()));
                        continue;
                    };
                    if last_resize != Some((s.id, size, epoch))
                        && resize_unless_attached(&targets, || {
                            if let Err(e) = ctx.tmux.resize(&s.tmux_name, size.0, size.1) {
                                log::debug!("resizing {}: {e:#}", s.tmux_name);
                            }
                        })
                    {
                        last_resize = Some((s.id, size, epoch));
                    }
                    let Ok(text) = ctx.tmux.capture(&s.tmux_name) else {
                        continue;
                    };
                    if last_capture.as_ref() != Some(&(s.id, text.clone())) {
                        last_capture = Some((s.id, text.clone()));
                        snapshot.lock().unwrap().preview = Some((s.id, text));
                    }
                }
                Job::Stats => {
                    if stats_busy.swap(true, Ordering::SeqCst) {
                        continue;
                    }
                    let (busy, tx, list) = (stats_busy.clone(), tx.clone(), sessions.clone());
                    std::thread::spawn(move || {
                        for s in list {
                            let (Some(wt), Some(base)) = (&s.worktree, &s.base) else {
                                continue;
                            };
                            if !wt.is_dir() {
                                continue;
                            }
                            if let Ok(st) = git::shortstat(wt, base) {
                                let _ = tx.send(Msg::Stats(s.id, st));
                            }
                        }
                        busy.store(false, Ordering::SeqCst);
                    });
                }
                Job::Prs => {
                    if prs_busy.swap(true, Ordering::SeqCst) {
                        continue;
                    }
                    let mut jobs = vec![];
                    for s in &sessions {
                        let (Some(repo), Some(wt), Some(branch)) =
                            (&s.repo, &s.worktree, &s.branch)
                        else {
                            continue;
                        };
                        let forge = *forges.entry(repo.clone()).or_insert_with(|| {
                            git::origin_url(repo).and_then(|u| pr::forge_for(&u))
                        });
                        if let Some(forge) = forge
                            && wt.is_dir()
                        {
                            jobs.push((s.id, wt.clone(), branch.clone(), forge));
                        }
                    }
                    let (busy, tx) = (prs_busy.clone(), tx.clone());
                    std::thread::spawn(move || {
                        for (id, wt, branch, forge) in jobs {
                            let _ = tx.send(Msg::Pr(id, pr::lookup(&wt, &branch, forge)));
                        }
                        busy.store(false, Ordering::SeqCst);
                    });
                }
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

pub fn less_without_quit(current: Option<&str>) -> String {
    let Some(current) = current else {
        return "R".into();
    };
    current
        .split_whitespace()
        .filter_map(|tok| {
            if tok == "--quit-if-one-screen" || tok == "--no-init" {
                None
            } else if tok.starts_with("--") {
                Some(tok.to_string())
            } else {
                let t = tok.replace(['F', 'X'], "");
                (!t.is_empty() && t != "-").then_some(t)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn scan_repos(tx: &Sender<Msg>, home: PathBuf) {
    spawn(tx, move || {
        Msg::Repos(picker::scan(&home, SCAN_DEPTH, SCAN_BUDGET))
    });
}

fn spawn<F>(tx: &Sender<Msg>, f: F)
where
    F: FnOnce() -> Msg + Send + 'static,
{
    let tx = tx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn suspend(terminal: &mut DefaultTerminal, mut cmd: Command) -> Result<()> {
    suspend_then(terminal, &mut cmd, false)
}

fn query_palette() -> Option<ui::Palette> {
    let mut options = terminal_colorsaurus::QueryOptions::default();
    options.timeout = Duration::from_millis(300);
    let palette = terminal_colorsaurus::color_palette(options).ok()?;
    let (bg, fg) = (
        palette.background.scale_to_8bit(),
        palette.foreground.scale_to_8bit(),
    );
    ui::set_tones(bg, fg);
    Some(ui::Palette::new(bg, fg))
}

fn wheel_arrows(on: bool) -> &'static str {
    if on { "\x1b[?1007h" } else { "\x1b[?1007l" }
}

fn set_wheel_arrows(on: bool) {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(wheel_arrows(on).as_bytes());
    let _ = out.flush();
}

fn suspend_then(terminal: &mut DefaultTerminal, cmd: &mut Command, erase_line: bool) -> Result<()> {
    disable_raw_mode()?;
    set_wheel_arrows(true);
    execute!(std::io::stdout(), LeaveAlternateScreen)?;
    let result = cmd.status();
    if erase_line {
        execute!(
            std::io::stdout(),
            crossterm::cursor::MoveToPreviousLine(1),
            crossterm::terminal::Clear(crossterm::terminal::ClearType::CurrentLine)
        )?;
    }
    enable_raw_mode()?;
    execute!(std::io::stdout(), EnterAlternateScreen)?;
    set_wheel_arrows(false);
    terminal.clear()?;
    result?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Window {
    Claude,
    Shell,
}

struct Runtime {
    ctx: Arc<Ctx>,
    tx: Sender<Msg>,
    app: App,
    targets: Arc<Mutex<PollTargets>>,
    snapshot: Arc<Mutex<Snapshot>>,
    pending: Option<(Uuid, Window)>,
    placeholders: HashSet<Uuid>,
    todos_seen: Option<std::time::SystemTime>,
    quit: bool,
}

impl Runtime {
    fn load_overview(&self) {
        if !self.ctx.config.metrics {
            return;
        }
        let dir = self.ctx.paths.status_dir.clone();
        let live: HashSet<String> = self
            .app
            .state
            .sessions
            .iter()
            .filter(|s| !s.paused)
            .map(|s| s.id.to_string())
            .collect();
        spawn(&self.tx, move || {
            let now = format::now();
            let since = now - crate::overview::LOAD_DAYS * 86_400;
            let events = crate::metrics::load(&dir, since);
            let tz = jiff::tz::TimeZone::system();
            Msg::Overview(crate::overview::summarize(&events, &live, now, &tz))
        });
    }

    fn log_metric(&self, event: crate::metrics::Event) {
        if self.ctx.config.metrics {
            let _ = crate::metrics::append(&self.ctx.paths.status_dir, &event);
        }
    }

    fn save(&mut self) {
        let mut state = self.app.state.clone();
        state
            .sessions
            .retain(|s| !self.placeholders.contains(&s.id));
        if let Err(e) = state.save(&self.ctx.paths.state_file) {
            log::error!("saving state: {e:#}");
            self.app.flash(format!("could not save state: {e:#}"));
        }
    }

    fn todo_op(&mut self, op: crate::todo::Op) {
        let added = match &op {
            crate::todo::Op::Add(t) => Some(t.group.clone()),
            _ => None,
        };
        match crate::todo::update(&self.ctx.paths.todos_file, &op) {
            Ok(list) => {
                self.app.todos = list;
                self.todos_seen = crate::todo::modified(&self.ctx.paths.todos_file);
                self.app.sync_todo_view();
                if let Some(g) = added
                    && self.app.todo_view.as_ref().is_none_or(|v| v.group != g)
                {
                    let label = rows::group_label(&g, &self.app.labels());
                    self.app.flash(format!("todo saved to {label}"));
                }
            }
            Err(e) => {
                log::error!("updating todos: {e:#}");
                self.app.flash(format!("could not save the todo: {e:#}"));
            }
        }
    }

    fn reload_todos(&mut self) -> bool {
        let seen = crate::todo::modified(&self.ctx.paths.todos_file);
        if seen == self.todos_seen {
            return false;
        }
        self.todos_seen = seen;
        match crate::todo::load(&self.ctx.paths.todos_file) {
            Ok(list) => {
                self.app.todos = list;
                self.app.sync_todo_view();
                true
            }
            Err(e) => {
                log::warn!("reloading todos: {e:#}");
                false
            }
        }
    }

    fn edit_todo(
        &mut self,
        terminal: &mut DefaultTerminal,
        target: crate::app::TodoTarget,
        text: String,
    ) -> Result<()> {
        let dir = self.ctx.paths.todos_file.parent().unwrap_or(&self.ctx.home);
        let file = crate::todo::draft_path(dir);
        let edited = std::fs::write(&file, &text)
            .map_err(anyhow::Error::from)
            .and_then(|()| suspend(terminal, crate::todo::editor_command(&file)))
            .and_then(|()| crate::todo::read_draft(&file));
        let text = match edited {
            Ok(t) => t,
            Err(e) => {
                let _ = std::fs::remove_file(&file);
                self.app.flash(format!("editor failed: {e:#}"));
                text
            }
        };
        self.app.dialog = Some(Dialog::Todo {
            target,
            input: crate::input::LineInput::new(text),
        });
        Ok(())
    }

    fn session(&self, id: Uuid) -> Option<Session> {
        self.app.state.session(id).cloned()
    }

    fn set_attached(&self, attached: bool) {
        let mut t = self.targets.lock().unwrap();
        t.attached = attached;
        t.resize_epoch += 1;
    }

    fn attach(&mut self, terminal: &mut DefaultTerminal, id: Uuid, window: Window) -> Result<()> {
        let Some(s) = self.session(id) else {
            return Ok(());
        };
        if self.placeholders.contains(&id) {
            self.app.flash("still starting");
            return Ok(());
        }
        if s.paused || self.app.creating.contains(&id) {
            self.pending = Some((id, window));
            return Ok(());
        }
        let name = s.tmux_name();
        let index = match window {
            Window::Claude => 0,
            Window::Shell => {
                let dir = s
                    .worktree
                    .clone()
                    .unwrap_or_else(|| self.ctx.paths.global_dir.clone());
                if let Err(e) = self.ctx.tmux.ensure_shell_window(&name, &dir) {
                    self.app.flash(err(e));
                    return Ok(());
                }
                1
            }
        };
        let label = format!(
            "{} · {}",
            s.name,
            rows::group_label(&s.group, &self.app.labels())
        );
        self.set_attached(true);
        let result = suspend_then(
            terminal,
            &mut self.ctx.tmux.attach_command(
                &name,
                index,
                &label,
                self.app.open_todos(&s.group),
                self.app.palette.map(|p| p.encode()).as_deref(),
            ),
            true,
        );
        self.set_attached(false);
        result
    }

    fn git_target(&mut self, id: Uuid) -> Option<(PathBuf, String)> {
        let s = self.session(id)?;
        match (s.worktree, s.base) {
            (Some(wt), Some(base)) if wt.is_dir() => Some((wt, base)),
            _ => {
                self.app.flash("worktree is missing");
                self.app.git = None;
                None
            }
        }
    }

    fn diff(&mut self, terminal: &mut DefaultTerminal, id: Uuid) -> Result<()> {
        let Some(s) = self.session(id) else {
            return Ok(());
        };
        let (Some(wt), Some(base)) = (&s.worktree, &s.base) else {
            return Ok(());
        };
        if !wt.is_dir() {
            self.app.flash("worktree is missing");
            return Ok(());
        }
        let mut cmd = match git::diff_command(wt, base) {
            Ok(cmd) => cmd,
            Err(e) => {
                self.app.flash(err(e));
                return Ok(());
            }
        };
        cmd.env(
            "LESS",
            less_without_quit(std::env::var("LESS").ok().as_deref()),
        );
        suspend(terminal, cmd)
    }

    fn effect(&mut self, terminal: &mut DefaultTerminal, e: Effect) -> Result<()> {
        let ctx = self.ctx.clone();
        match e {
            Effect::Quit => self.quit = true,
            Effect::Save => self.save(),
            Effect::Attach(id) => self.attach(terminal, id, Window::Claude)?,
            Effect::Shell(id) => self.attach(terminal, id, Window::Shell)?,
            Effect::Diff(id) => self.diff(terminal, id)?,
            Effect::Todo(op) => self.todo_op(op),
            Effect::TodoEditor(target, text) => self.edit_todo(terminal, target, text)?,
            Effect::Create {
                group,
                name,
                in_place,
                todo,
            } => {
                let id = Uuid::new_v4();
                let prompt = todo.and_then(|t| self.app.todo(t)).map(|t| t.text.clone());
                if let Some(t) = todo
                    && prompt.is_some()
                {
                    self.todo_op(crate::todo::Op::Start(t, id));
                }
                self.app.state.sessions.push(Session {
                    id,
                    name: name.clone(),
                    group: group.clone(),
                    branch: None,
                    base: None,
                    worktree: None,
                    created_at: format::now(),
                    paused: false,
                });
                self.app.creating.insert(id);
                self.placeholders.insert(id);
                self.app.selection = Some(Selection::Session(id));
                spawn(&self.tx, move || {
                    let prompt = prompt.as_deref();
                    let r = match &group {
                        Group::Global => lifecycle::create_global_session(&ctx, id, &name, prompt),
                        Group::Project(repo) if in_place => {
                            lifecycle::create_in_place_session(&ctx, id, repo, &name, prompt)
                        }
                        Group::Project(repo) => {
                            lifecycle::create_project_session(&ctx, id, repo, &name, prompt)
                        }
                    };
                    Msg::Created(id, r.map_err(err))
                });
            }
            Effect::ScanRepos => scan_repos(&self.tx, ctx.home.clone()),
            Effect::LoadGit(id) => {
                if let Some((wt, base)) = self.git_target(id) {
                    spawn(&self.tx, move || {
                        Msg::Git(id, git::status(&wt, &base, GIT_LOG).map_err(err))
                    });
                }
            }
            Effect::GitDetail(id, item) => {
                if let Some((wt, _)) = self.git_target(id) {
                    spawn(&self.tx, move || {
                        let text = git::detail(&wt, &item).unwrap_or_else(err);
                        Msg::GitDetail(id, item, text)
                    });
                }
            }
            Effect::GitPager(id, item) => {
                if let Some((wt, _)) = self.git_target(id) {
                    let mut cmd = git::item_command(&wt, &item);
                    cmd.env(
                        "LESS",
                        less_without_quit(std::env::var("LESS").ok().as_deref()),
                    );
                    suspend(terminal, cmd)?;
                }
            }
            Effect::LoadTranscript(id, conversations) => {
                let dir = crate::transcript::claude_dir(&ctx.home);
                spawn(&self.tx, move || {
                    Msg::Transcript(id, crate::transcript::load(&dir, &conversations))
                });
            }
            Effect::AddProject(path, group) => spawn(&self.tx, move || {
                Msg::ProjectAdded(
                    git::toplevel(&path).map_err(|_| "not a git repository".to_string()),
                    group,
                )
            }),
            Effect::PrepareKill(id) => {
                if let Some(s) = self.session(id) {
                    spawn(&self.tx, move || {
                        Msg::KillPlan(id, lifecycle::kill_plan(&ctx, &s).map_err(err))
                    });
                }
            }
            Effect::Kill(id) => {
                if let Some(s) = self.session(id) {
                    self.app.creating.insert(id);
                    spawn(&self.tx, move || {
                        Msg::Killed(id, lifecycle::kill(&ctx, &s).map_err(err))
                    });
                }
            }
            Effect::DeleteRecord(id) => match crate::history::remove(&ctx.paths.history_file, id) {
                Ok(()) => {
                    let name = self.app.killed(id).map(|k| k.name.clone());
                    self.app.drop_record(id);
                    if let Some(name) = name {
                        self.app.flash(format!("deleted {name} from koketang"));
                    }
                }
                Err(e) => self
                    .app
                    .flash(format!("could not delete the record: {e:#}")),
            },
            Effect::Pause(id) => {
                if let Some(s) = self.session(id) {
                    spawn(&self.tx, move || {
                        Msg::Paused(id, lifecycle::pause(&ctx, &s).map_err(err))
                    });
                }
            }
            Effect::Resume(id) => {
                if let Some(s) = self.session(id) {
                    self.app.creating.insert(id);
                    spawn(&self.tx, move || {
                        Msg::Resumed(id, lifecycle::start(&ctx, &s).map_err(err))
                    });
                }
            }
            Effect::Restart(id) => {
                if let Some(s) = self.session(id) {
                    self.app.creating.insert(id);
                    spawn(&self.tx, move || {
                        Msg::Resumed(id, lifecycle::restart(&ctx, &s).map_err(err))
                    });
                }
            }
        }
        Ok(())
    }

    fn apply_snapshot(&mut self) -> bool {
        let snap = std::mem::take(&mut *self.snapshot.lock().unwrap());
        if snap.is_empty() {
            return false;
        }
        if let Some(map) = snap.statuses {
            self.app.statuses = map;
        }
        if let Some(map) = snap.costs {
            self.app.costs = map;
        }
        if let Some(usd) = snap.spent {
            self.app.spent = usd;
        }
        if let Some(map) = snap.usage {
            self.app.usage = map;
        }
        if let Some(live) = snap.live
            && lifecycle::reconcile(&mut self.app.state, &live, &self.app.creating)
        {
            self.save();
        }
        if let Some((id, text)) = snap.preview {
            self.app.previews.insert(id, text);
        }
        true
    }
    fn message(&mut self, terminal: &mut DefaultTerminal, msg: Msg) -> Result<()> {
        match msg {
            Msg::Overview(snap) => self.app.overview = Some(snap),
            Msg::Transcript(id, entries) => {
                self.app.transcripts.insert(id, entries);
            }
            Msg::Git(id, Ok(status)) => {
                self.app.git_status.insert(id, status);
                for e in self.app.git_loaded(id) {
                    self.effect(terminal, e)?;
                }
            }
            Msg::Git(_, Err(e)) => self.app.flash(e),
            Msg::GitDetail(id, item, text) => {
                let current = self.app.git.as_ref().and_then(|g| {
                    let rows = self.app.git_rows();
                    (g.id == id)
                        .then(|| rows.get(g.cursor).and_then(crate::git_view::item))
                        .flatten()
                });
                if current.as_ref() == Some(&item) {
                    self.app.git_detail = Some((item, text));
                }
            }
            Msg::Repos(repos) => {
                self.app.repos = repos;
                self.app.scanning = false;
            }
            Msg::Stats(id, st) => {
                self.app.stats.insert(id, st);
            }
            Msg::Pr(id, pr) => match pr {
                Some(pr) => {
                    self.app.prs.insert(id, pr);
                }
                None => {
                    self.app.prs.remove(&id);
                }
            },
            Msg::Created(id, result) => {
                self.app.creating.remove(&id);
                self.placeholders.remove(&id);
                match result {
                    Ok(created) if self.app.state.session(id).is_none() => {
                        let ctx = self.ctx.clone();
                        let s = created.session;
                        spawn(&self.tx, move || {
                            Msg::Killed(s.id, lifecycle::kill(&ctx, &s).map_err(err))
                        });
                    }
                    Ok(created) => {
                        if let Some(s) = self.app.state.session_mut(id) {
                            let name = s.name.clone();
                            *s = created.session;
                            s.name = name;
                        }
                        self.save();
                        if !created.warnings.is_empty() {
                            self.app.flash(created.warnings.join("; "));
                        }
                    }
                    Err(e) => {
                        log::error!("creating session: {e}");
                        self.app.forget(id);
                        self.todo_op(crate::todo::Op::Abort(id));
                        self.app.flash(e);
                    }
                }
            }
            Msg::KillPlan(id, result) => match result {
                Ok(plan) => self.app.open_kill_confirm(id, plan),
                Err(e) => self.app.flash(e),
            },
            Msg::Killed(id, result) => {
                self.app.creating.remove(&id);
                match result {
                    Ok(plan) => {
                        let s = self.session(id);
                        self.log_metric(crate::metrics::Event::Killed {
                            t: crate::format::now(),
                            id: id.to_string(),
                        });
                        if let Some(sess) = &s {
                            let killed = crate::history::record_from_disk(
                                &self.ctx.paths.status_dir,
                                sess,
                                plan.keep_branch,
                                crate::format::now(),
                            );
                            if let Err(e) =
                                crate::history::append(&self.ctx.paths.history_file, &killed)
                            {
                                log::warn!("recording {id} in history: {e:#}");
                            }
                            self.app.history.push(killed);
                        }
                        self.app.forget(id);
                        self.todo_op(crate::todo::Op::Finish(id, crate::format::now()));
                        let _ = std::fs::remove_file(
                            self.ctx.paths.status_dir.join(format!("{id}.json")),
                        );
                        if let Err(e) = cost::retire(&self.ctx.paths.status_dir, &id.to_string()) {
                            log::warn!("keeping {id}'s cost in the running total: {e:#}");
                        }
                        self.app.spent = cost::spent(&self.ctx.paths.status_dir);
                        usage::remove(&self.ctx.paths.status_dir, &id.to_string());
                        self.save();
                        if !plan.warnings.is_empty() {
                            self.app.flash(plan.warnings.join("; "));
                        } else if let Some(b) =
                            s.and_then(|s| s.branch).filter(|_| plan.keep_branch)
                        {
                            self.app
                                .flash(format!("branch {b} kept, it has unpushed commits"));
                        } else {
                            self.app.flash("killed");
                        }
                    }
                    Err(e) => {
                        log::error!("killing session: {e}");
                        self.app.flash(e);
                    }
                }
            }
            Msg::Paused(id, result) => match result {
                Ok(()) => {
                    if let Some(s) = self.app.state.session_mut(id) {
                        s.paused = true;
                    }
                    self.log_metric(crate::metrics::Event::Paused {
                        t: crate::format::now(),
                        id: id.to_string(),
                    });
                    self.save();
                }
                Err(e) => self.app.flash(e),
            },
            Msg::Resumed(id, result) => {
                self.app.creating.remove(&id);
                match result {
                    Ok(()) => {
                        let sid = id.to_string();
                        if let Some(st) = status::read(&self.ctx.paths.status_dir, &sid) {
                            self.log_metric(crate::metrics::Event::Status {
                                t: crate::format::now(),
                                id: sid,
                                activity: st.activity,
                            });
                        }
                        if let Some(s) = self.app.state.session_mut(id) {
                            s.paused = false;
                        }
                        self.save();
                        if let Some((pid, window)) = self.pending.take() {
                            if pid == id {
                                self.attach(terminal, id, window)?;
                            } else {
                                self.pending = Some((pid, window));
                            }
                        }
                    }
                    Err(e) => {
                        if self.pending.is_some_and(|(pid, _)| pid == id) {
                            self.pending = None;
                        }
                        self.app.flash(e);
                    }
                }
            }
            Msg::ProjectAdded(result, group) => match result {
                Ok(path) => {
                    if self.app.state.add_project(path.clone(), group) {
                        self.save();
                    } else {
                        self.app.flash("project already added");
                    }
                    if let Some(g) = self.app.state.group_of(&path) {
                        self.app.folded_groups.remove(g);
                    }
                    self.app.selection = Some(Selection::Heading(Group::Project(path)));
                }
                Err(e) => self.app.flash(e),
            },
        }
        Ok(())
    }

    fn publish_targets(&self, size: Rect) {
        let preview = match self.app.screen {
            Screen::Home => ui::preview_area(size).map(|r| (r.width, r.height)),
            Screen::Dashboard | Screen::Sessions => None,
        };
        let mut t = self.targets.lock().unwrap();
        t.sessions = poll_sessions(&self.app.state, &self.app.creating);
        t.selected = self.app.selected_session().map(|s| s.id);
        t.preview = preview;
    }
}

const OVERVIEW_REFRESH: Duration = Duration::from_secs(30);

pub fn run(ctx: Ctx, state: State, cwd: PathBuf) -> Result<()> {
    let ctx = Arc::new(ctx);
    let (tx, rx): (Sender<Msg>, Receiver<Msg>) = mpsc::channel();
    let targets = Arc::new(Mutex::new(PollTargets::default()));
    let snapshot = Arc::new(Mutex::new(Snapshot::default()));
    let mut app = App::new(state, cwd, ctx.home.clone());
    app.animations = ctx.config.animations;
    app.metrics_on = ctx.config.metrics;
    app.budget = ctx.config.monthly_budget.filter(|b| *b > 0.0);
    app.scanning = true;
    {
        let mut t = targets.lock().unwrap();
        t.sessions = poll_sessions(&app.state, &app.creating);
    }
    {
        let (ctx, targets, snapshot, tx) =
            (ctx.clone(), targets.clone(), snapshot.clone(), tx.clone());
        std::thread::spawn(move || poller(ctx, targets, snapshot, tx));
    }
    scan_repos(&tx, ctx.home.clone());
    app.palette = query_palette();
    app.history = crate::history::load(&ctx.paths.history_file);
    let todos_seen = crate::todo::modified(&ctx.paths.todos_file);
    app.todos = crate::todo::load(&ctx.paths.todos_file).unwrap_or_else(|e| {
        log::warn!("loading todos: {e:#}");
        Vec::new()
    });
    let mut terminal = ratatui::init();
    set_wheel_arrows(false);
    let mut rt = Runtime {
        ctx,
        tx,
        app,
        targets,
        snapshot,
        pending: None,
        placeholders: HashSet::new(),
        todos_seen,
        quit: false,
    };
    let result = event_loop(&mut terminal, &mut rt, &rx);
    set_wheel_arrows(true);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, rt: &mut Runtime, rx: &Receiver<Msg>) -> Result<()> {
    let mut last_draw = Instant::now() - Duration::from_secs(10);
    let mut dirty = true;
    let mut last_frame = Instant::now();
    let mut last_git = Instant::now();
    let mut last_overview: Option<Instant> = None;
    let mut last_todos = Instant::now();
    while !rt.quit {
        if last_todos.elapsed() >= TODO_RELOAD {
            last_todos = Instant::now();
            dirty |= rt.reload_todos();
        }
        if rt.app.screen != Screen::Dashboard {
            last_overview = None;
        } else if last_overview.is_none_or(|t| t.elapsed() >= OVERVIEW_REFRESH) {
            last_overview = Some(Instant::now());
            rt.load_overview();
        }
        if let Some(id) = rt.app.git.as_ref().map(|g| g.id)
            && last_git.elapsed() >= GIT_REFRESH
        {
            last_git = Instant::now();
            rt.effect(terminal, Effect::LoadGit(id))?;
        }
        if rt.app.animating() && last_frame.elapsed() >= FRAME {
            rt.app.frame += 1;
            last_frame = Instant::now();
            dirty = true;
        }
        let size = terminal.size()?;
        let area = Rect::new(0, 0, size.width, size.height);
        rt.publish_targets(area);
        if dirty || last_draw.elapsed() >= Duration::from_secs(1) {
            let labels = rt.app.labels();
            terminal.draw(|f| ui::draw(f, &rt.app, &labels))?;
            last_draw = Instant::now();
            dirty = false;
        }
        // Before the channel, or a stale live list could pause a just-created session.
        let mut received = rt.apply_snapshot();
        while let Ok(msg) = rx.try_recv() {
            rt.message(terminal, msg)?;
            received = true;
        }
        if received {
            rt.app.sync_selection();
            dirty = true;
        }
        let wait = if rt.app.animating() {
            Duration::from_millis(30)
        } else {
            Duration::from_millis(100)
        };
        if event::poll(wait)? {
            match event::read()? {
                Event::Key(key) => {
                    for e in rt.app.on_key(key) {
                        rt.effect(terminal, e)?;
                    }
                    rt.app.sync_selection();
                }
                Event::Resize(..) => {}
                _ => continue,
            }
            dirty = true;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran(t: u64) -> Timers {
        Timers {
            statuses: Some(t),
            capture: Some(t),
            stats: Some(t),
            prs: Some(t),
        }
    }

    #[test]
    fn wheel_arrow_keys_toggle_alternate_scroll() {
        assert_eq!(wheel_arrows(false), "\x1b[?1007l");
        assert_eq!(wheel_arrows(true), "\x1b[?1007h");
    }

    #[test]
    fn no_resize_while_attached() {
        let targets = Mutex::new(PollTargets::default());
        let mut calls = 0;
        assert!(resize_unless_attached(&targets, || calls += 1));
        targets.lock().unwrap().attached = true;
        assert!(!resize_unless_attached(&targets, || calls += 1));
        targets.lock().unwrap().attached = false;
        assert!(resize_unless_attached(&targets, || calls += 1));
        assert_eq!(calls, 2);
    }

    #[test]
    fn diff_pager_never_quits_early() {
        assert_eq!(less_without_quit(None), "R");
        assert_eq!(less_without_quit(Some("FRX")), "R");
        assert_eq!(less_without_quit(Some("-X --no-init -R")), "-R");
        assert_eq!(less_without_quit(Some("-F -R --mouse")), "-R --mouse");
        assert_eq!(less_without_quit(Some("--quit-if-one-screen -R")), "-R");
        assert_eq!(less_without_quit(Some("")), "");
    }

    #[test]
    fn everything_due_at_start() {
        assert_eq!(
            next_due(0, &Timers::default()),
            [Job::Statuses, Job::Capture, Job::Stats, Job::Prs]
        );
    }

    #[test]
    fn intervals() {
        let t = ran(1000);
        assert_eq!(next_due(1100, &t), []);
        assert_eq!(next_due(1250, &t), [Job::Statuses]);
        assert_eq!(next_due(1500, &t), [Job::Statuses, Job::Capture]);
        assert_eq!(
            next_due(6000, &t),
            [Job::Statuses, Job::Capture, Job::Stats]
        );
        assert_eq!(
            next_due(61_000, &t),
            [Job::Statuses, Job::Capture, Job::Stats, Job::Prs]
        );
    }

    #[test]
    fn clock_going_backwards_is_due() {
        assert_eq!(
            next_due(10, &ran(1000)),
            [Job::Statuses, Job::Capture, Job::Stats, Job::Prs]
        );
    }
}
