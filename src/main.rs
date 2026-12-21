use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

use anyhow::{Context, Result};
use koketang::claude::write_hook_settings;
use koketang::config::Config;
use koketang::lifecycle::{self, Ctx};
use koketang::paths::{self, Paths};
use koketang::state::State;
use koketang::tmux::{self, Tmux};
use koketang::{cost, format, metrics, runtime};

fn hook() -> ! {
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(|| {
        let mut stdin = String::new();
        if std::io::stdin().read_to_string(&mut stdin).is_err() {
            return;
        }
        let dir = match paths::var("STATUS_DIR") {
            Some(d) => std::path::PathBuf::from(d),
            None => match Paths::from_env() {
                Ok(p) => p.status_dir,
                Err(_) => return,
            },
        };
        let id = paths::var("ID");
        metrics::record_hook(
            &dir,
            &stdin,
            format::now(),
            id.as_deref(),
            metrics::enabled(),
        );
    });
    std::process::exit(0);
}

fn statusline() -> ! {
    std::panic::set_hook(Box::new(|_| {}));
    let mut stdin = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut stdin);
    let text = String::from_utf8_lossy(&stdin).into_owned();
    let _ = std::panic::catch_unwind(|| {
        if let (Some(dir), Some(id)) = (paths::var("STATUS_DIR"), paths::var("ID")) {
            let run = paths::var("RUN").unwrap_or_default();
            let dir = std::path::Path::new(&dir);
            metrics::record_statusline(dir, &id, &run, &text, format::now(), metrics::enabled());
        }
    });
    let project = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v["workspace"]["project_dir"].as_str().map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok());
    let config = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")));
    if let (Some(project), Some(config)) = (project, config)
        && let Some(cmd) = cost::user_statusline(&project, &config)
        && let Ok(mut child) = Command::new("/bin/sh")
            .arg("-c")
            .arg(cmd)
            .stdin(Stdio::piped())
            .spawn()
    {
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(&stdin);
        }
        let _ = child.wait();
    }
    std::process::exit(0);
}

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn lock(paths: &Paths) -> Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&paths.lock_file)
        .with_context(|| format!("opening {}", paths.lock_file.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e).context("locking"),
    }
}

fn start() -> Result<ExitCode> {
    if !tmux::available() {
        eprintln!("koketang needs tmux");
        return Ok(ExitCode::FAILURE);
    }
    if !git_available() {
        eprintln!("koketang needs git");
        return Ok(ExitCode::FAILURE);
    }
    let paths = Paths::from_env()?;
    paths.ensure_dirs()?;
    let Some(_lock) = lock(&paths)? else {
        eprintln!("koketang is already running");
        return Ok(ExitCode::FAILURE);
    };
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.log_dir.join("koketang.log"))?;
    let _ = simplelog::WriteLogger::init(log::LevelFilter::Info, simplelog::Config::default(), log);

    let config = Config::load(&paths.config_file)?;
    if let Err(e) = metrics::prune(&paths.status_dir, format::now()) {
        log::warn!("pruning metrics: {e:#}");
    }
    let mut state = State::load(&paths.state_file)?;
    let home = std::env::var_os("HOME")
        .map(Into::into)
        .context("HOME is not set")?;
    let tmux = Tmux {
        socket: tmux::socket_name(paths::var("SOCKET")),
        conf: paths.tmux_conf.clone(),
    };
    let exe = std::env::current_exe()?;
    tmux.write_conf(&exe)?;
    if let Err(e) = tmux.reload_conf() {
        log::warn!("reloading tmux.conf: {e:#}");
    }
    write_hook_settings(&paths.claude_settings, &exe)?;

    let live = tmux.live_sessions()?;
    if lifecycle::reconcile(&mut state, &live, &Default::default()) {
        state.save(&paths.state_file)?;
    }
    log::info!("starting with {} sessions", state.sessions.len());
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(&home));
    let ctx = Ctx {
        paths,
        config,
        tmux,
        claude_program: "claude".into(),
        home,
    };
    runtime::run(ctx, state, cwd)?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("hook") => hook(),
        Some("statusline") => statusline(),
        Some("todo") => {
            let mut args = std::env::args_os().skip(2);
            let state = args.next().map(PathBuf::from);
            let socket = args.next().map(|s| s.to_string_lossy().into_owned());
            return match koketang::capture::run(state, socket) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("koketang: {e:#}");
                    ExitCode::FAILURE
                }
            };
        }
        _ => {}
    }
    match start() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("koketang: {e:#}");
            ExitCode::FAILURE
        }
    }
}
