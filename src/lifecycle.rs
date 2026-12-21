use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use uuid::Uuid;

use crate::claude::{claude_command, launch_kind, pane_command};
use crate::config::Config;
use crate::paths::Paths;
use crate::state::{Group, Session, State};
use crate::tmux::Tmux;
use crate::{format, git, slug, status};

pub struct Ctx {
    pub paths: Paths,
    pub config: Config,
    pub tmux: Tmux,
    pub claude_program: String,
    pub home: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Created {
    pub session: Session,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct KillPlan {
    pub uncommitted: Vec<String>,
    pub keep_branch: bool,
    pub warnings: Vec<String>,
}

pub fn create_project_session(
    ctx: &Ctx,
    id: Uuid,
    repo: &Path,
    name: &str,
    prompt: Option<&str>,
) -> Result<Created> {
    let settings = ctx.config.settings_for(repo, &ctx.home);
    let base = git::resolve_base(repo, settings.base.as_deref())?;
    let branch = slug::branch_name(&settings.branch_prefix, name, |b| {
        git::branch_exists(repo, b)
    });
    let dir_name = repo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".into());
    let worktree = ctx.paths.worktrees_dir.join(dir_name).join(format!(
        "{}-{}",
        slug::slugify(name),
        slug::short_id(&id)
    ));
    if let Some(parent) = worktree.parent() {
        std::fs::create_dir_all(parent)?;
    }
    git::worktree_add(repo, &worktree, &branch, &base.rev)?;

    let mut warnings: Vec<String> = base.warning.into_iter().collect();
    for entry in &settings.copy {
        let src = repo.join(entry);
        if !src.exists() {
            warnings.push(format!("copy: {entry} not found"));
            continue;
        }
        if let Err(e) = copy_path(&src, &worktree.join(entry)) {
            warnings.push(format!("copy: {entry} failed: {e}"));
        }
    }

    let session = Session {
        id,
        name: name.to_string(),
        group: Group::Project(repo.to_path_buf()),
        branch: Some(branch.clone()),
        base: Some(base.rev),
        worktree: Some(worktree.clone()),
        created_at: format::now(),
        paused: false,
    };
    if let Err(e) = launch(ctx, &session, settings.setup.as_deref(), prompt) {
        let _ = git::worktree_remove(repo, &worktree);
        let _ = git::delete_branch(repo, &branch);
        return Err(e);
    }
    Ok(Created { session, warnings })
}

pub fn create_in_place_session(
    ctx: &Ctx,
    id: Uuid,
    repo: &Path,
    name: &str,
    prompt: Option<&str>,
) -> Result<Created> {
    let settings = ctx.config.settings_for(repo, &ctx.home);
    let base = git::resolve_base(repo, settings.base.as_deref())?;
    let session = Session {
        id,
        name: name.to_string(),
        group: Group::Project(repo.to_path_buf()),
        branch: None,
        base: Some(base.rev),
        worktree: Some(repo.to_path_buf()),
        created_at: format::now(),
        paused: false,
    };
    launch(ctx, &session, None, prompt)?;
    Ok(Created {
        session,
        warnings: base.warning.into_iter().collect(),
    })
}

pub fn create_global_session(
    ctx: &Ctx,
    id: Uuid,
    name: &str,
    prompt: Option<&str>,
) -> Result<Created> {
    std::fs::create_dir_all(&ctx.paths.global_dir)?;
    let session = Session {
        id,
        name: name.to_string(),
        group: Group::Global,
        branch: None,
        base: None,
        worktree: None,
        created_at: format::now(),
        paused: false,
    };
    launch(ctx, &session, None, prompt)?;
    Ok(Created {
        session,
        warnings: Vec::new(),
    })
}

fn session_dir(ctx: &Ctx, s: &Session) -> PathBuf {
    s.worktree
        .clone()
        .unwrap_or_else(|| ctx.paths.global_dir.clone())
}

fn launch(ctx: &Ctx, s: &Session, setup: Option<&str>, prompt: Option<&str>) -> Result<()> {
    let cwd = session_dir(ctx, s);
    if !cwd.is_dir() {
        bail!("{} is missing", cwd.display());
    }
    let status = status::read(&ctx.paths.status_dir, &s.id.to_string());
    let claude = claude_command(
        &ctx.claude_program,
        launch_kind(status.as_ref(), &s.id),
        &s.id,
        &s.name,
        &ctx.paths.claude_settings,
        prompt,
    );
    ctx.tmux.new_session(
        &s.tmux_name(),
        &cwd,
        &pane_command(
            &s.id,
            &ctx.paths.status_dir,
            setup,
            &claude,
            ctx.config.metrics,
        ),
    )
}

pub fn start(ctx: &Ctx, s: &Session) -> Result<()> {
    launch(ctx, s, None, None)
}

pub fn restart(ctx: &Ctx, s: &Session) -> Result<()> {
    let _ = ctx.tmux.kill_session(&s.tmux_name());
    launch(ctx, s, None, None)
}

pub fn pause(ctx: &Ctx, s: &Session) -> Result<()> {
    ctx.tmux.kill_session(&s.tmux_name())
}

fn project_parts(s: &Session) -> Option<(&Path, &Path, &str)> {
    match &s.group {
        Group::Project(repo) => Some((repo, s.worktree.as_deref()?, s.branch.as_deref()?)),
        Group::Global => None,
    }
}

const REPO_MISSING: &str = "project folder is missing, the worktree folder is left in place";

pub fn kill_plan(_ctx: &Ctx, s: &Session) -> Result<KillPlan> {
    let Some((repo, worktree, branch)) = project_parts(s) else {
        return Ok(KillPlan::default());
    };
    if !repo.is_dir() {
        return Ok(KillPlan {
            uncommitted: Vec::new(),
            keep_branch: true,
            warnings: vec![REPO_MISSING.into()],
        });
    }
    let mut warnings = Vec::new();
    let uncommitted = if worktree.is_dir() {
        git::uncommitted(worktree).unwrap_or_else(|e| {
            warnings.push(format!("could not list uncommitted files: {e:#}"));
            Vec::new()
        })
    } else {
        Vec::new()
    };
    let keep_branch = git::branch_exists(repo, branch)
        && !git::branch_safe_to_delete(repo, branch, s.base.as_deref().unwrap_or("HEAD"))
            .unwrap_or(false);
    Ok(KillPlan {
        uncommitted,
        keep_branch,
        warnings,
    })
}

pub fn kill(ctx: &Ctx, s: &Session) -> Result<KillPlan> {
    let mut plan = kill_plan(ctx, s)?;
    ctx.tmux.kill_session(&s.tmux_name())?;
    if let Some((repo, worktree, branch)) = project_parts(s)
        && repo.is_dir()
    {
        if let Err(e) = git::worktree_remove(repo, worktree) {
            plan.warnings.push(format!("worktree not removed: {e:#}"));
        }
        if !plan.keep_branch
            && let Err(e) = git::delete_branch(repo, branch)
        {
            plan.keep_branch = true;
            plan.warnings.push(format!("branch not deleted: {e:#}"));
        }
    }
    Ok(plan)
}

pub fn reconcile(state: &mut State, live: &[String], creating: &HashSet<Uuid>) -> bool {
    let mut changed = false;
    for s in &mut state.sessions {
        if creating.contains(&s.id) {
            continue;
        }
        let paused = !live.contains(&s.tmux_name());
        if s.paused != paused {
            s.paused = paused;
            changed = true;
        }
    }
    changed
}

pub fn worktree_missing(s: &Session) -> bool {
    s.worktree.as_ref().is_some_and(|w| !w.exists())
}

fn copy_path(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_path(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        std::fs::copy(src, dst)?;
    }
    Ok(())
}
