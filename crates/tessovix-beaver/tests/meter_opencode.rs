//! `beaver meter --agent opencode` reads only the session tables of the OpenCode database. All
//! data here is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

use db::{MILLION, SECRET, fixture};

#[path = "meter_opencode/db.rs"]
mod db;

/// A window that holds the invented rows on each date of the test run.
const ALL_DAYS: &str = "100000";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-opencode-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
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
        .env_remove("OPENCODE_DB");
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

const JSON: [&str; 5] = ["--agent", "opencode", "--days", ALL_DAYS, "--json"];

fn close(value: &Value, want: f64) -> bool {
    (value.as_f64().unwrap() - want).abs() < 1e-9
}

fn assert_report(value: &Value) {
    assert_eq!(value["files_read"], 1, "{value}");
    assert_eq!(value["unreadable_files"], 0);
    assert_eq!(value["skipped_lines"], 0);
    assert_eq!(value["totals"]["requests"], 4);
    assert_eq!(value["totals"]["sessions"], 3);
    assert_eq!(value["totals"]["user_prompts"], 2);
    // a1: 0.66 + 0.66 + 0.022 + 1.98 = 3.322 (its recorded 99 does not count). a2: recorded
    // 0.25. a3: 3.00. a4: 0.60.
    assert!(close(&value["totals"]["cost_usd"], 7.172), "{value}");
    assert!(close(&value["recorded_cost_usd"], 0.25), "{value}");
    assert_eq!(value["unpriced_models"], json!([]));
    assert_eq!(value["subagents"]["requests"], 1);
    assert!(close(&value["subagents"]["cost_usd"], 0.60), "{value}");
    assert!(close(&value["main"]["cost_usd"], 6.572), "{value}");
}

#[test]
fn reads_a_wal_database_with_an_open_writer_and_after_it_closed() {
    let tmp = TempDir::new();
    let dir = tmp.0.join("data/opencode");
    let writer = fixture(&dir);
    assert!(dir.join("opencode.db-wal").metadata().unwrap().len() > 0);
    assert_report(&json_of(command(&tmp.0, &JSON)));
    // The writer can still write.
    writer
        .execute("UPDATE session_v2 SET title = 'new'", [])
        .unwrap();
    writer.close().unwrap();
    assert!(!dir.join("opencode.db-wal").exists());
    let before = std::fs::read(dir.join("opencode.db")).unwrap();
    assert_report(&json_of(command(&tmp.0, &JSON)));
    assert!(std::fs::read(dir.join("opencode.db")).unwrap() == before);
}

#[test]
fn reports_the_cache_split_tools_and_short_ids() {
    let tmp = TempDir::new();
    drop(fixture(&tmp.0.join("data/opencode")));
    let value = json_of(command(&tmp.0, &JSON));
    let types: Vec<(&str, u64)> = value["token_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["tokens"].as_u64().unwrap()))
        .collect();
    let want = [
        ("new input", 2 * MILLION + 10),
        ("cache write", MILLION),
        ("cache read", MILLION),
        ("output", 2 * MILLION),
    ];
    assert_eq!(types, want);
    let mut ids: Vec<&str> = value["top_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["session"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["aaaa1111", "bbbb2222", "cccc3333"]);
    let tools: Vec<(&str, u64, u64)> = value["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let number = |key: &str| t[key].as_u64().unwrap();
            (
                t["name"].as_str().unwrap(),
                number("calls"),
                number("errors"),
            )
        })
        .collect();
    // The failed call has the larger result: its text and its error message.
    assert_eq!(tools, [("edit", 1, 1), ("bash", 1, 0)]);
    assert_eq!(value["failure_loops"], 0);
}

#[test]
fn prints_no_content_no_token_and_no_path() {
    let tmp = TempDir::new();
    drop(fixture(&tmp.0.join("data/opencode")));
    let json = stdout(&command(&tmp.0, &JSON).output().unwrap());
    let args = ["--agent", "opencode", "--days", ALL_DAYS];
    let text = stdout(&command(&tmp.0, &args).output().unwrap());
    for output in [&json, &text] {
        assert!(
            !output.contains(SECRET) && !output.contains("/w/"),
            "{output}"
        );
        assert!(!output.contains("ses_"), "{output}");
    }
    for part in [
        "requests: 4",
        "Cost that the agent recorded (no split by type): $0.2500",
        "Title requests and removed (reverted) messages are not in the report.",
    ] {
        assert!(text.contains(part), "{part} not in {text}");
    }
}

#[test]
fn finds_the_database_with_each_location_rule() {
    let tmp = TempDir::new();
    let requests = |command: Command| json_of(command)["totals"]["requests"].clone();
    drop(fixture(&tmp.0.join(".local/share/opencode")));
    let mut home = command(&tmp.0, &JSON);
    home.env_remove("XDG_DATA_HOME");
    assert_eq!(requests(home), 4);
    let other = tmp.0.join("other");
    drop(fixture(&other));
    let mut dir = command(&tmp.0, &JSON);
    dir.arg("--dir").arg(&other);
    assert_eq!(requests(dir), 4);
    let named = other.join("named.db");
    std::fs::rename(other.join("opencode.db"), &named).unwrap();
    let mut absolute = command(&tmp.0, &JSON);
    absolute.env("OPENCODE_DB", &named);
    assert_eq!(requests(absolute), 4);
    let data = tmp.0.join("data/opencode");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::rename(&named, data.join("relative.db")).unwrap();
    let mut relative = command(&tmp.0, &JSON);
    relative.env("OPENCODE_DB", "relative.db");
    assert_eq!(requests(relative), 4);
}

#[test]
fn fails_without_a_database_and_counts_a_bad_file_as_unreadable() {
    let tmp = TempDir::new();
    let out = command(&tmp.0, &["--agent", "opencode"]).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("no log directory exists: use --dir or set OPENCODE_DB"),
        "{error}"
    );
    let mut missing = command(&tmp.0, &JSON);
    missing.arg("--dir").arg(&tmp.0);
    assert!(!missing.output().unwrap().status.success());
    assert!(!tmp.0.join("opencode.db").exists());
    std::fs::write(tmp.0.join("opencode.db"), SECRET.repeat(100)).unwrap();
    let mut bad = command(&tmp.0, &JSON);
    bad.arg("--dir").arg(&tmp.0);
    let out = bad.output().unwrap();
    assert!(!String::from_utf8_lossy(&out.stderr).contains(SECRET));
    let value: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(value["unreadable_files"], 1);
    assert_eq!(value["files_read"], 0);
}
