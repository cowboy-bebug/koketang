mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{git, repo_with_remote};
use koketang::config::{Config, ProjectConfig};
use koketang::lifecycle::{self, Ctx};
use koketang::paths::Paths;
use koketang::state::{Group, Session, State};
use koketang::status::{self, Activity, Status};
use koketang::tmux::Tmux;
use uuid::Uuid;

struct Env {
    ctx: Ctx,
    log: PathBuf,
    repo: common::Repo,
    _tmp: tempfile::TempDir,
}

impl Drop for Env {
    fn drop(&mut self) {
        common::kill_tmux_server(&self.ctx.tmux.socket);
    }
}

fn env(copy: &[&str], setup: Option<&str>) -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let paths = Paths::with_roots(
        &root.join("config"),
        &root.join("state"),
        &root.join("data"),
    );
    paths.ensure_dirs().unwrap();
    let repo = repo_with_remote();
    let log = root.join("fake.log");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-claude.sh");
    let wrapper = root.join("claude wrapper.sh");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nKKT_FAKE_LOG='{}' exec '{}' \"$@\"\n",
            log.display(),
            fixture.display()
        ),
    )
    .unwrap();
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&wrapper)
        .status()
        .unwrap();
    let config = Config {
        branch_prefix: String::new(),
        animations: false,
        metrics: false,
        monthly_budget: None,
        projects: vec![ProjectConfig {
            path: repo.work.to_string_lossy().into_owned(),
            copy: copy.iter().map(|s| s.to_string()).collect(),
            setup: setup.map(String::from),
            base: None,
            branch_prefix: None,
        }],
    };
    let tmux = Tmux {
        socket: format!("kkt-test-{}", &Uuid::new_v4().simple().to_string()[..12]),
        conf: paths.tmux_conf.clone(),
    };
    tmux.write_conf(std::path::Path::new("/bin/koketang"))
        .unwrap();
    let ctx = Ctx {
        paths,
        config,
        tmux,
        claude_program: wrapper.to_string_lossy().into_owned(),
        home: root.clone(),
    };
    Env {
        ctx,
        log,
        repo,
        _tmp: tmp,
    }
}

fn wait_for(f: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn log_lines(e: &Env, n: usize) -> Vec<String> {
    assert!(
        wait_for(|| std::fs::read_to_string(&e.log)
            .map(|t| t.lines().count() >= n)
            .unwrap_or(false)),
        "fake claude never logged {n} lines"
    );
    std::fs::read_to_string(&e.log)
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

fn live(e: &Env, s: &Session) -> bool {
    e.ctx.tmux.live_sessions().unwrap().contains(&s.tmux_name())
}

#[test]
fn create_project_session_end_to_end() {
    let e = env(&[".env.local", "missing.txt"], Some("touch setup-ran"));
    std::fs::write(e.repo.work.join(".env.local"), "SECRET=1\n").unwrap();
    let id = Uuid::new_v4();
    let created =
        lifecycle::create_project_session(&e.ctx, id, &e.repo.work, "vet partner", None).unwrap();
    let s = &created.session;
    let short = &id.simple().to_string()[..8];
    let wt = e
        .ctx
        .paths
        .worktrees_dir
        .join("app")
        .join(format!("vet-partner-{short}"));
    assert_eq!(s.id, id);
    assert_eq!(s.name, "vet partner");
    assert_eq!(s.group, Group::Project(e.repo.work.clone()));
    assert_eq!(s.worktree.as_deref(), Some(wt.as_path()));
    assert_eq!(s.branch.as_deref(), Some("vet-partner"));
    assert_eq!(s.base.as_deref(), Some("origin/main"));
    assert!(!s.paused);
    assert_eq!(
        std::fs::read_to_string(wt.join(".env.local")).unwrap(),
        "SECRET=1\n"
    );
    assert!(wait_for(|| wt.join("setup-ran").exists()));
    let lines = log_lines(&e, 2);
    assert!(
        lines[0].starts_with(&format!("--session-id {id} --name vet partner --settings ")),
        "{}",
        lines[0]
    );
    assert_eq!(lines[1], wt.to_string_lossy());
    assert_eq!(created.warnings, vec!["copy: missing.txt not found"]);
    assert!(live(&e, s));
}

#[test]
fn in_place_session_runs_in_repo_and_kill_leaves_it_alone() {
    let e = env(&[".env.local"], Some("touch setup-ran"));
    std::fs::write(e.repo.work.join(".env.local"), "SECRET=1\n").unwrap();
    std::fs::write(e.repo.work.join("wip.txt"), "wip\n").unwrap();
    let head = git(&e.repo.work, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let created =
        lifecycle::create_in_place_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "on main", None)
            .unwrap();
    let s = &created.session;
    assert_eq!(s.worktree.as_deref(), Some(e.repo.work.as_path()));
    assert_eq!(s.branch, None);
    assert_eq!(s.base.as_deref(), Some("origin/main"));
    let lines = log_lines(&e, 2);
    assert_eq!(lines[1], e.repo.work.to_string_lossy());
    assert!(live(&e, s));

    let plan = lifecycle::kill(&e.ctx, s).unwrap();
    assert!(plan.uncommitted.is_empty());
    assert!(!live(&e, s));
    assert!(!e.repo.work.join("setup-ran").exists());
    assert_eq!(
        std::fs::read_to_string(e.repo.work.join("wip.txt")).unwrap(),
        "wip\n"
    );
    assert_eq!(
        git(&e.repo.work, &["rev-parse", "--abbrev-ref", "HEAD"]),
        head
    );
}

#[test]
fn second_session_with_same_name_gets_suffix() {
    let e = env(&[], None);
    let a = lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "dup", None)
        .unwrap();
    let b = lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "dup", None)
        .unwrap();
    assert_eq!(a.session.branch.as_deref(), Some("dup"));
    assert_eq!(b.session.branch.as_deref(), Some("dup-2"));
}

#[test]
fn failed_setup_leaves_shell() {
    let e = env(&[], Some("false"));
    let created =
        lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "broken", None)
            .unwrap();
    let name = created.session.tmux_name();
    assert!(wait_for(|| e
        .ctx
        .tmux
        .capture(&name)
        .map(|c| c.contains("koketang: setup failed"))
        .unwrap_or(false)));
    std::thread::sleep(Duration::from_secs(1));
    assert!(live(&e, &created.session));
}

#[test]
fn global_session_runs_in_global_dir() {
    let e = env(&[], None);
    let odd = "it's \"odd\" $HOME 🦀";
    let created = lifecycle::create_global_session(&e.ctx, Uuid::new_v4(), odd, None).unwrap();
    let s = &created.session;
    assert_eq!(s.group, Group::Global);
    assert_eq!(s.branch, None);
    assert_eq!(s.worktree, None);
    let lines = log_lines(&e, 2);
    assert!(
        lines[0].contains(&format!("--name {odd} --settings")),
        "{}",
        lines[0]
    );
    assert_eq!(lines[1], e.ctx.paths.global_dir.to_string_lossy());
}

#[test]
fn pause_then_resume_fresh() {
    let e = env(&[], None);
    let id = Uuid::new_v4();
    let created =
        lifecycle::create_project_session(&e.ctx, id, &e.repo.work, "pausable", None).unwrap();
    let s = created.session;
    let wt = s.worktree.clone().unwrap();
    log_lines(&e, 2);
    std::fs::write(wt.join("wip.txt"), "wip\n").unwrap();
    lifecycle::pause(&e.ctx, &s).unwrap();
    assert!(!live(&e, &s));
    assert_eq!(
        std::fs::read_to_string(wt.join("wip.txt")).unwrap(),
        "wip\n"
    );

    lifecycle::start(&e.ctx, &s).unwrap();
    let lines = log_lines(&e, 4);
    assert!(
        lines[2].starts_with(&format!("--session-id {id} ")),
        "{}",
        lines[2]
    );
    assert_eq!(lines[3], wt.to_string_lossy());
    lifecycle::pause(&e.ctx, &s).unwrap();

    let st = Status {
        activity: Activity::Idle,
        at: 0,
        detail: None,
        pending_tool: None,
        last_message: None,
        prompted: true,
        resume_id: None,
        conversations: vec![],
    };
    status::write(&e.ctx.paths.status_dir, &id.to_string(), &st).unwrap();
    lifecycle::start(&e.ctx, &s).unwrap();
    let lines = log_lines(&e, 6);
    assert!(
        lines[4].starts_with(&format!("--resume {id} --name pausable ")),
        "{}",
        lines[4]
    );
}

#[test]
fn restart_relaunches_the_same_conversation() {
    let e = env(&[], None);
    let id = Uuid::new_v4();
    let created =
        lifecycle::create_project_session(&e.ctx, id, &e.repo.work, "restartable", None).unwrap();
    let s = created.session;
    log_lines(&e, 2);
    let st = Status {
        activity: Activity::Idle,
        at: 0,
        detail: None,
        pending_tool: None,
        last_message: None,
        prompted: true,
        resume_id: Some("conv-2".into()),
        conversations: vec![],
    };
    status::write(&e.ctx.paths.status_dir, &id.to_string(), &st).unwrap();
    lifecycle::restart(&e.ctx, &s).unwrap();
    assert!(live(&e, &s));
    let lines = log_lines(&e, 4);
    assert!(
        lines[2].starts_with("--resume conv-2 --name restartable "),
        "{}",
        lines[2]
    );
    lifecycle::pause(&e.ctx, &s).unwrap();
    lifecycle::restart(&e.ctx, &s).unwrap();
    assert!(live(&e, &s));
    lifecycle::pause(&e.ctx, &s).unwrap();
}

#[test]
fn start_with_missing_worktree_errs() {
    let e = env(&[], None);
    let created =
        lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "gone", None)
            .unwrap();
    let s = created.session;
    lifecycle::pause(&e.ctx, &s).unwrap();
    std::fs::remove_dir_all(s.worktree.as_ref().unwrap()).unwrap();
    assert!(lifecycle::worktree_missing(&s));
    assert!(lifecycle::start(&e.ctx, &s).is_err());
}

#[test]
fn kill_keeps_unpushed_branch() {
    let e = env(&[], None);
    let created =
        lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "unpushed", None)
            .unwrap();
    let s = created.session;
    let wt = s.worktree.clone().unwrap();
    std::fs::write(wt.join("work.txt"), "w\n").unwrap();
    git(&wt, &["add", "work.txt"]);
    git(&wt, &["commit", "-q", "-m", "work"]);
    std::fs::write(wt.join("scratch.txt"), "s\n").unwrap();
    let plan = lifecycle::kill_plan(&e.ctx, &s).unwrap();
    assert!(plan.keep_branch);
    assert_eq!(plan.uncommitted, vec!["scratch.txt"]);
    let done = lifecycle::kill(&e.ctx, &s).unwrap();
    assert!(done.keep_branch);
    assert!(!wt.exists());
    assert!(!live(&e, &s));
    assert!(koketang::git::branch_exists(&e.repo.work, "unpushed"));
}

#[test]
fn kill_deletes_clean_branch() {
    let e = env(&[], None);
    let created =
        lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "clean", None)
            .unwrap();
    let s = created.session;
    let plan = lifecycle::kill(&e.ctx, &s).unwrap();
    assert!(!plan.keep_branch);
    assert!(plan.uncommitted.is_empty());
    assert!(!koketang::git::branch_exists(&e.repo.work, "clean"));
}

#[test]
fn kill_after_manual_cleanup() {
    let e = env(&[], None);
    let created =
        lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "manual", None)
            .unwrap();
    let s = created.session;
    lifecycle::pause(&e.ctx, &s).unwrap();
    std::fs::remove_dir_all(s.worktree.as_ref().unwrap()).unwrap();
    git(&e.repo.work, &["worktree", "prune"]);
    git(&e.repo.work, &["branch", "-q", "-D", "manual"]);
    let plan = lifecycle::kill(&e.ctx, &s).unwrap();
    assert!(plan.uncommitted.is_empty());
}

#[test]
fn kill_with_missing_repo_drops_session_and_keeps_folder() {
    let e = env(&[], None);
    let created =
        lifecycle::create_project_session(&e.ctx, Uuid::new_v4(), &e.repo.work, "moved", None)
            .unwrap();
    let s = created.session;
    let wt = s.worktree.clone().unwrap();
    std::fs::write(wt.join("precious.txt"), "keep\n").unwrap();
    std::fs::rename(&e.repo.work, e.repo.work.with_file_name("moved-away")).unwrap();
    let plan = lifecycle::kill_plan(&e.ctx, &s).unwrap();
    assert!(plan.keep_branch);
    assert!(!plan.warnings.is_empty());
    let done = lifecycle::kill(&e.ctx, &s).unwrap();
    assert!(
        done.warnings
            .iter()
            .any(|w| w.contains("project folder is missing")),
        "{:?}",
        done.warnings
    );
    assert!(!live(&e, &s));
    assert_eq!(
        std::fs::read_to_string(wt.join("precious.txt")).unwrap(),
        "keep\n"
    );
}

#[test]
fn kill_global_session() {
    let e = env(&[], None);
    let created = lifecycle::create_global_session(&e.ctx, Uuid::new_v4(), "g", None).unwrap();
    let plan = lifecycle::kill(&e.ctx, &created.session).unwrap();
    assert!(!plan.keep_branch);
    assert!(!live(&e, &created.session));
    assert!(e.ctx.paths.global_dir.exists());
}

fn bare(name: &str, paused: bool) -> Session {
    Session {
        id: Uuid::new_v4(),
        name: name.into(),
        group: Group::Global,
        branch: None,
        base: None,
        worktree: None,
        created_at: 0,
        paused,
    }
}

#[test]
fn reconcile_marks_paused() {
    let alive = bare("alive", false);
    let dead = bare("dead", false);
    let starting = bare("starting", false);
    let back = bare("back", true);
    let mut state = State {
        groups: vec![],
        projects: vec![],
        sessions: vec![alive.clone(), dead.clone(), starting.clone(), back.clone()],
    };
    let live = vec![alive.tmux_name(), back.tmux_name()];
    let creating: HashSet<Uuid> = [starting.id].into();
    assert!(lifecycle::reconcile(&mut state, &live, &creating));
    assert!(!state.session(alive.id).unwrap().paused);
    assert!(state.session(dead.id).unwrap().paused);
    assert!(!state.session(starting.id).unwrap().paused);
    assert!(!state.session(back.id).unwrap().paused);
    assert!(!lifecycle::reconcile(&mut state, &live, &creating));
}
