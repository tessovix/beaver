//! `beaver meter --agent codex` reads only the Codex session logs. All data here is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const SECRET: &str = "SECRET-MARKER-4d7e";
/// A window that holds the invented lines on each date of the test run.
const ALL_DAYS: &str = "100000";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-codex-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A session log with one prompt, one tool call and one request.
fn session(thread: &str) -> String {
    let line = |kind: &str, payload: Value| {
        let value = json!({"timestamp": "2026-11-20T10:00:00Z", "type": kind,
            "payload": payload});
        format!("{value}\n")
    };
    [
        line(
            "session_meta",
            json!({"id": thread, "cwd": format!("/w/{SECRET}"), "source": "cli",
                "instructions": SECRET}),
        ),
        line("turn_context", json!({"model": "gpt-6.2-sol"})),
        line(
            "event_msg",
            json!({"type": "user_message", "message": SECRET}),
        ),
        line(
            "response_item",
            json!({"type": "function_call", "name": "shell", "call_id": format!("c-{thread}"),
                "arguments": SECRET}),
        ),
        line(
            "response_item",
            json!({"type": "function_call_output", "call_id": format!("c-{thread}"),
                "output": SECRET}),
        ),
        line(
            "token_usage_record",
            json!({"thread_id": thread, "response_id": format!("r-{thread}"),
                "usage": {"input_tokens": 1000, "cached_input_tokens": 400,
                    "output_tokens": 10}}),
        ),
    ]
    .concat()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A Codex home with two session logs, a compressed log and files that the meter must not read.
fn fixture(home: &Path) {
    write(
        &home.join("sessions/2026/11/20/rollout-a.jsonl"),
        &session("aaaaaaaa-1"),
    );
    write(
        &home.join("archived_sessions/rollout-b.jsonl"),
        &session("bbbbbbbb-2"),
    );
    write(&home.join("sessions/2026/11/rollout-c.jsonl.zst"), SECRET);
    write(&home.join("sessions/notes.json"), &session("cccccccc-3"));
    write(&home.join("history.jsonl"), &session("dddddddd-4"));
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
        .env("CODEX_HOME", home.join("codex"));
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

fn json_of(mut command: Command) -> Value {
    serde_json::from_str(&stdout(&command.output().unwrap())).unwrap()
}

const JSON: [&str; 5] = ["--agent", "codex", "--days", ALL_DAYS, "--json"];

#[test]
fn reads_the_session_logs_of_codex_home_and_prints_no_content() {
    let tmp = TempDir::new();
    // There is no auth.json: the meter does not need it.
    fixture(&tmp.0.join("codex"));
    let json = stdout(&command(&tmp.0, &JSON).output().unwrap());
    let args = ["--agent", "codex", "--days", ALL_DAYS];
    let text = stdout(&command(&tmp.0, &args).output().unwrap());
    assert!(!json.contains(SECRET) && !text.contains(SECRET));
    assert!(!json.contains("/w/") && !text.contains("/w/"));
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["files_read"], 2);
    assert_eq!(value["compressed_files"], 1);
    assert_eq!(value["skipped_lines"], 0);
    assert_eq!(value["totals"]["requests"], 2);
    assert_eq!(value["totals"]["sessions"], 2);
    assert_eq!(value["totals"]["user_prompts"], 2);
    // Two times: 600 x 2 + 400 x 0.10 + 10 x 10, per million.
    let cost = value["totals"]["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.00268).abs() < 1e-9, "{cost}");
    for part in [
        "requests: 2",
        "gpt-6.2-sol",
        "failure loops: -",
        "NOTE: Compressed log files that Beaver did not read: 1. The numbers can be too low.",
        "also for a ChatGPT plan",
    ] {
        assert!(text.contains(part), "{part} not in {text}");
    }
}

#[test]
fn uses_the_home_directory_without_codex_home() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join(".codex"));
    let mut defaults = command(&tmp.0, &JSON);
    defaults.env_remove("CODEX_HOME");
    assert_eq!(json_of(defaults)["files_read"], 2);
}

#[test]
fn reads_only_the_directory_of_the_dir_option() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join("codex"));
    let mut only = command(&tmp.0, &JSON);
    only.arg("--dir").arg(tmp.0.join("codex/archived_sessions"));
    let value = json_of(only);
    assert_eq!(value["files_read"], 1);
    assert!(value.get("compressed_files").is_none());
}

#[test]
fn fails_with_a_clear_message_without_a_log_directory() {
    let tmp = TempDir::new();
    let out = command(&tmp.0, &["--agent", "codex"]).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("no log directory exists"), "{error}");
    assert!(error.contains("CODEX_HOME"), "{error}");
}

#[test]
fn cannot_read_the_logs_of_opencode() {
    let tmp = TempDir::new();
    let dir = tmp.0.to_str().unwrap();
    let args = ["--agent", "opencode", "--dir", dir];
    let out = command(&tmp.0, &args).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("Beaver cannot read the logs of opencode yet"),
        "{error}"
    );
}

#[test]
fn shows_the_end_of_a_codex_session_id() {
    let tmp = TempDir::new();
    let sessions = tmp.0.join("codex/sessions");
    // Two ids that start with the same time part.
    for end in ["aaaa", "bbbb"] {
        let thread = format!("01900000-0000-7000-8000-00000000{end}");
        write(
            &sessions.join(format!("rollout-{end}.jsonl")),
            &session(&thread),
        );
    }
    let value = json_of(command(&tmp.0, &JSON));
    let mut ids: Vec<&str> = value["top_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["session"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["0000aaaa", "0000bbbb"]);
}
