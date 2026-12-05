use std::io::Write;
use std::process::{Command, Stdio};

fn run(dir: &std::path::Path, config: &std::path::Path, input: &str) -> (bool, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_koketang"))
        .arg("statusline")
        .current_dir(dir)
        .env("KOKETANG_ID", "kkt1")
        .env("KOKETANG_RUN", "run1")
        .env("KOKETANG_STATUS_DIR", dir.join("status"))
        .env("CLAUDE_CONFIG_DIR", config)
        .env("XDG_STATE_HOME", dir.join("xdg"))
        .env("XDG_CONFIG_HOME", dir.join("xdg"))
        .env("XDG_DATA_HOME", dir.join("xdg"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn payload(dir: &std::path::Path) -> String {
    payload_at(dir, 1.25)
}

fn payload_at(dir: &std::path::Path, usd: f64) -> String {
    serde_json::json!({
        "session_id": "conv-1",
        "cost": { "total_cost_usd": usd },
        "model": { "display_name": "Opus 5.5" },
        "workspace": { "project_dir": dir },
    })
    .to_string()
}

#[test]
fn records_cost_and_runs_the_users_status_line() {
    let d = tempfile::tempdir().unwrap();
    let config = d.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    let cmd = "printf 'user:'; grep -o conv-1";
    std::fs::write(
        config.join("settings.json"),
        serde_json::json!({ "statusLine": { "type": "command", "command": cmd } }).to_string(),
    )
    .unwrap();
    run(d.path(), &config, &payload_at(d.path(), 0.0));
    let (ok, out) = run(d.path(), &config, &payload(d.path()));
    assert!(ok);
    assert_eq!(out.trim(), "user:conv-1");
    assert_eq!(
        koketang::cost::total(&d.path().join("status"), "kkt1"),
        Some(1.25)
    );
    let usage = koketang::usage::read(&d.path().join("status"), "kkt1").unwrap();
    assert_eq!(usage.model.as_deref(), Some("Opus 5.5"));
}

#[test]
fn without_a_user_status_line_prints_nothing() {
    let d = tempfile::tempdir().unwrap();
    let config = d.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    let (ok, out) = run(d.path(), &config, &payload(d.path()));
    assert!(ok);
    assert_eq!(out, "");
}

#[test]
fn bad_input_still_runs_the_users_status_line() {
    let d = tempfile::tempdir().unwrap();
    let config = d.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.json"),
        r#"{"statusLine":{"type":"command","command":"echo still here"}}"#,
    )
    .unwrap();
    let (ok, out) = run(d.path(), &config, "garbage");
    assert!(ok);
    assert_eq!(out.trim(), "still here");
}
