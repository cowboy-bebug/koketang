use std::fs::{File, OpenOptions, TryLockError};
use std::io::Read;
use std::process::{Command, ExitCode};

use anyhow::{Context, Result};
use kaninabe::claude::write_hook_settings;
use kaninabe::config::Config;
use kaninabe::lifecycle::{self, Ctx};
use kaninabe::paths::Paths;
use kaninabe::state::State;
use kaninabe::tmux::{self, Tmux};
use kaninabe::{format, runtime, status};

fn hook() -> ! {
	std::panic::set_hook(Box::new(|_| {}));
	let _ = std::panic::catch_unwind(|| {
		let mut stdin = String::new();
		if std::io::stdin().read_to_string(&mut stdin).is_err() {
			return;
		}
		let dir = match std::env::var_os("KANINABE_STATUS_DIR") {
			Some(d) => std::path::PathBuf::from(d),
			None => match Paths::from_env() {
				Ok(p) => p.status_dir,
				Err(_) => return,
			},
		};
		let id = std::env::var("KANINABE_ID").ok();
		status::run_hook(&dir, &stdin, format::now(), id.as_deref());
	});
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
		eprintln!("kaninabe needs tmux");
		return Ok(ExitCode::FAILURE);
	}
	if !git_available() {
		eprintln!("kaninabe needs git");
		return Ok(ExitCode::FAILURE);
	}
	let paths = Paths::from_env()?;
	paths.ensure_dirs()?;
	let Some(_lock) = lock(&paths)? else {
		eprintln!("kaninabe is already running");
		return Ok(ExitCode::FAILURE);
	};
	let log = OpenOptions::new()
		.create(true)
		.append(true)
		.open(paths.log_dir.join("kaninabe.log"))?;
	let _ = simplelog::WriteLogger::init(log::LevelFilter::Info, simplelog::Config::default(), log);

	let config = Config::load(&paths.config_file)?;
	let mut state = State::load(&paths.state_file)?;
	let home = std::env::var_os("HOME")
		.map(Into::into)
		.context("HOME is not set")?;
	let tmux = Tmux {
		socket: "kaninabe".into(),
		conf: paths.tmux_conf.clone(),
	};
	tmux.write_conf()?;
	write_hook_settings(&paths.claude_settings, &std::env::current_exe()?)?;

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
	if std::env::args().nth(1).as_deref() == Some("hook") {
		hook();
	}
	match start() {
		Ok(code) => code,
		Err(e) => {
			eprintln!("kaninabe: {e:#}");
			ExitCode::FAILURE
		}
	}
}
