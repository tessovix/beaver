//! `beaver meter` reads only the session logs of the directory. All data here is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const SECRET: &str = "SECRET-MARKER-91bc";
/// A window that holds the invented lines on each date of the test run.
const ALL_DAYS: &str = "100000";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-meter-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn line(id: &str, cwd: &str, sidechain: bool) -> String {
    let value = json!({
        "type": "assistant", "sessionId": "11112222-3333", "requestId": id,
        "timestamp": "2026-11-20T10:00:00Z", "cwd": cwd, "isSidechain": sidechain,
        "message": {"id": id, "model": "claude-sonnet-4",
            "content": [{"type": "text", "text": SECRET}],
            "usage": {"input_tokens": 1000, "output_tokens": 10}}
    });
    format!("{value}\n")
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A config directory with a session file, a subagent file and files that the meter must not read.
fn fixture() -> TempDir {
    let tmp = TempDir::new();
    let project = tmp.0.join("projects").join(SECRET);
    write(&project.join("s.jsonl"), &line("m1", "/w/alpha", false));
    write(
        &project.join("s/subagents/agent.jsonl"),
        &line("m2", "/w/beta", true),
    );
    write(&project.join(".credentials.json"), &line("m3", "/w", false));
    write(&project.join("notes.jsonl.bak"), &line("m4", "/w", false));
    write(&tmp.0.join("outside/o.jsonl"), &line("m5", "/w", false));
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(tmp.0.join("outside/o.jsonl"), project.join("link.jsonl")).unwrap();
        symlink(tmp.0.join("outside"), project.join("linked-dir")).unwrap();
    }
    tmp
}

fn meter(home: &Path, args: &[&str]) -> Output {
    command(home, args).output().unwrap()
}

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_beaver"));
    command
        .arg("meter")
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("LOCALAPPDATA", home.join("data"))
        .env("CLAUDE_CONFIG_DIR", home);
    command
}

fn stdout(out: &Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn reads_only_session_logs_and_prints_no_content() {
    let tmp = fixture();
    let dir = tmp.0.join("projects");
    let dir = dir.to_str().unwrap();
    let json = stdout(&meter(
        &tmp.0,
        &["--dir", dir, "--days", ALL_DAYS, "--json"],
    ));
    let text = stdout(&meter(&tmp.0, &["--dir", dir, "--days", ALL_DAYS]));
    assert!(!json.contains(SECRET) && !text.contains(SECRET));
    assert!(!json.contains("/w/") && !text.contains("/w/"));
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["files_read"], 2);
    assert_eq!(value["totals"]["requests"], 2);
    assert_eq!(value["totals"]["sessions"], 1);
    assert_eq!(value["subagents"]["requests"], 1);
    assert!(text.contains("requests: 2"), "{text}");
}

#[test]
fn uses_the_claude_config_dir_and_the_project_filter() {
    let tmp = fixture();
    let out = stdout(&meter(
        &tmp.0,
        &["--days", ALL_DAYS, "--project", "beta", "--json"],
    ));
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["totals"]["requests"], 1);
    assert_eq!(value["main"]["requests"], 0);
}

/// A session file with one user prompt.
fn write_prompt(path: &Path, text: &str) {
    let value = json!({"type": "user", "sessionId": text,
        "timestamp": "2026-11-20T10:00:00Z", "message": {"content": text}});
    write(path, &format!("{value}\n"));
}

/// The number of prompts and the number of files that a run read.
fn prompts_and_files(mut command: Command) -> (u64, u64) {
    let value: Value = serde_json::from_str(&stdout(&command.output().unwrap())).unwrap();
    let number = |v: &Value| v.as_u64().unwrap();
    (
        number(&value["totals"]["user_prompts"]),
        number(&value["files_read"]),
    )
}

#[test]
fn reads_all_log_directories_and_each_file_one_time() {
    let tmp = TempDir::new();
    let (one, xdg, home) = (tmp.0.join("one"), tmp.0.join("xdg"), tmp.0.join(".claude"));
    write_prompt(&one.join("projects/a.jsonl"), "a");
    write_prompt(&xdg.join("claude/projects/b.jsonl"), "b");
    write_prompt(&home.join("projects/c.jsonl"), "c");
    let args = ["--days", ALL_DAYS, "--json"];
    // A list with one directory two times, and one directory that does not exist.
    let list = [&one, &one, &home, &tmp.0.join("none")]
        .map(|p| p.to_str().unwrap().to_owned())
        .join(",");
    let mut listed = command(&tmp.0, &args);
    listed.env("CLAUDE_CONFIG_DIR", list);
    assert_eq!(prompts_and_files(listed), (2, 2));
    let defaults = || {
        let mut cmd = command(&tmp.0, &args);
        cmd.env_remove("CLAUDE_CONFIG_DIR")
            .env("XDG_CONFIG_HOME", &xdg);
        cmd
    };
    assert_eq!(prompts_and_files(defaults()), (2, 2));
    // The two default locations can be the same directory.
    #[cfg(unix)]
    {
        std::fs::remove_dir_all(xdg.join("claude")).unwrap();
        std::os::unix::fs::symlink(&home, xdg.join("claude")).unwrap();
        assert_eq!(prompts_and_files(defaults()), (1, 1));
    }
    // `--dir` replaces all default directories.
    let dir = one.join("projects");
    let mut with_dir = defaults();
    with_dir.arg("--dir").arg(dir);
    assert_eq!(prompts_and_files(with_dir), (1, 1));
}

#[test]
fn uses_the_price_file_of_the_data_dir() {
    let tmp = fixture();
    write(
        &tmp.0.join("data/beaver/prices.json"),
        r#"{"sonnet":{"input":1000,"cache_read":0,"cache_write":0,"output":0}}"#,
    );
    let out = stdout(&meter(&tmp.0, &["--days", ALL_DAYS, "--json"]));
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["totals"]["cost_usd"], 2.0);
}

#[test]
fn a_warning_goes_to_stderr_and_keeps_the_json_clean() {
    let tmp = fixture();
    write(&tmp.0.join("data/beaver/prices.json"), "not json");
    let out = command(&tmp.0, &["--days", ALL_DAYS, "--json"])
        .env_remove("RUST_LOG")
        .output()
        .unwrap();
    let value: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(value["totals"]["requests"], 2);
    let warnings = String::from_utf8_lossy(&out.stderr);
    assert!(warnings.contains("prices.json"), "{warnings}");
}

#[test]
fn fails_with_a_clear_message_without_a_log_directory() {
    let tmp = TempDir::new();
    let out = command(&tmp.0, &[])
        .env_remove("CLAUDE_CONFIG_DIR")
        .env("XDG_CONFIG_HOME", tmp.0.join("xdg"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("no log directory exists"), "{error}");
}

#[test]
fn a_short_window_hides_old_lines_and_bad_arguments_fail() {
    let tmp = fixture();
    let old = line("m9", "/w", false).replace("2026-11-20", "2001-01-01");
    write(&tmp.0.join("old/old.jsonl"), &old);
    let dir = tmp.0.join("old");
    let out = stdout(&meter(&tmp.0, &["--dir", dir.to_str().unwrap(), "--json"]));
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["totals"]["requests"], 0);
    assert!(!meter(&tmp.0, &["--days", "0"]).status.success());
    let missing = tmp.0.join("missing");
    let out = meter(&tmp.0, &["--dir", missing.to_str().unwrap()]);
    assert!(!out.status.success());
}
