use std::io::Read;

use kaninabe::{format, paths::Paths, status};

fn hook() {
	std::panic::set_hook(Box::new(|_| {}));
	let _ = std::panic::catch_unwind(|| {
		let mut stdin = String::new();
		if std::io::stdin().read_to_string(&mut stdin).is_err() {
			return;
		}
		if let Ok(paths) = Paths::from_env() {
			status::run_hook(&paths.status_dir, &stdin, format::now());
		}
	});
	std::process::exit(0);
}

fn main() {
	if std::env::args().nth(1).as_deref() == Some("hook") {
		hook();
	}
}
