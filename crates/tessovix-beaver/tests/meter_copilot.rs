//! `beaver meter --agent copilot-cli` reads only the GitHub Copilot CLI session logs. All data
//! here is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const SECRET: &str = "SECRET-MARKER-gh01";
/// A window that holds the invented lines on each date of the test run.
const ALL_DAYS: &str = "100000";
const TIME: &str = "2026-11-20T10:00:00.000Z";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-copilot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn event(kind: &str, id: &str, data: Value) -> Value {
    json!({"type": kind, "data": data, "id": id, "timestamp": TIME, "parentId": null})
}

fn start(session: &str, cwd: &str, model: &str) -> Value {
    event(
        "session.start",
        &format!("{session}-start"),
        json!({"sessionId": session, "copilotVersion": "1.0.0",
            "context": {"cwd": format!("/w/{cwd}/{SECRET}")}, "selectedModel": model}),
    )
}

fn prompt(id: &str, data: Value) -> Value {
    event("user.message", id, data)
}

/// A shutdown event with the totals of one model.
fn shutdown(id: &str, usage: Value) -> Value {
    event(
        "session.shutdown",
        id,
        json!({"modelMetrics": {"gpt-5": {"requests": {"count": 3}, "usage": usage}}}),
    )
}

/// Session a: two usage records, so its shutdown does not count.
fn session_a() -> Vec<Value> {
    let nested = json!({"usage": {"apiCallId": "c1", "model": "gpt-5", "inputTokens": 10000,
        "cacheReadTokens": 6000, "cacheWriteTokens": 2000, "outputTokens": 500,
        "reasoningTokens": 100}});
    let flat = json!({"apiCallId": "c2", "parentToolCallId": "t1", "inputTokens": 1000,
        "outputTokens": 100});
    vec![
        start("sess-0000-aaaa1111", "alpha", "gpt-4.1"),
        prompt("u1", json!({"content": SECRET, "source": "user"})),
        event("session.usage_record", "r1", nested),
        event(
            "assistant.message",
            "m1",
            json!({"model": "gpt-5", "content": SECRET,
                "toolRequests": [{"toolCallId": "t1", "name": "bash", "arguments": SECRET}]}),
        ),
        event(
            "tool.execution_start",
            "x1",
            json!({"toolCallId": "t1", "toolName": "bash", "arguments": {"command": SECRET}}),
        ),
        event(
            "tool.execution_complete",
            "x2",
            json!({"toolCallId": "t1", "success": false, "result": {"content": "abcdefgh"}}),
        ),
        prompt(
            "u2",
            json!({"content": format!("<system_notification>{SECRET}</system_notification>")}),
        ),
        prompt(
            "u3",
            json!({"content": SECRET, "source": "agent-explore", "parentToolCallId": "t1"}),
        ),
        event("session.usage_record", "r2", flat),
        event(
            "assistant.message",
            "m2",
            json!({"model": "claude-sonnet-4", "parentToolCallId": "t1"}),
        ),
        shutdown(
            "s1",
            json!({"inputTokens": 9_000_000, "outputTokens": 9_000_000}),
        ),
    ]
}

/// Session b: no usage record, so its shutdown totals count.
fn session_b() -> Vec<Value> {
    let usage = json!({"inputTokens": 4000, "outputTokens": 200, "cacheReadTokens": 3000,
        "cacheWriteTokens": 0});
    vec![
        start("sess-0000-bbbb2222", "beta", "gpt-5"),
        prompt("u1", json!({"content": SECRET})),
        shutdown("s1", usage),
    ]
}

fn write(path: &Path, lines: &[Value], tail: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(path, text + tail).unwrap();
}

/// A `session-state` directory with two sessions and files that the meter must not read.
fn fixture(state: &Path) {
    write(&state.join("sess-a/events.jsonl"), &session_a(), "");
    let broken = "{\"type\": \"session.usage_record\", \"data\": {\"inputTo";
    write(&state.join("sess-b/events.jsonl"), &session_b(), broken);
    let stray = [event(
        "session.usage_record",
        "r9",
        json!({"apiCallId": "c9", "model": "gpt-5", "inputTokens": 999}),
    )];
    write(&state.join("sess-a/files/x.jsonl"), &stray, "");
    write(&state.join("sess-a/files/events.jsonl"), &stray, "");
}

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_beaver"));
    command
        .arg("meter")
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("COPILOT_HOME")
        .env("XDG_DATA_HOME", home.join("data"))
        .env("LOCALAPPDATA", home.join("data"));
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

const JSON: [&str; 5] = ["--agent", "copilot-cli", "--days", ALL_DAYS, "--json"];

fn close(value: &Value, want: f64) -> bool {
    (value.as_f64().unwrap() - want).abs() < 1e-9
}

#[test]
fn reports_tokens_cost_tools_and_prompts_of_the_home_directory() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join(".copilot/session-state"));
    let value = json_of(command(&tmp.0, &JSON));
    assert_eq!(value["files_read"], 2);
    assert_eq!(value["skipped_lines"], 1);
    assert_eq!(value["totals"]["requests"], 3);
    assert_eq!(value["totals"]["sessions"], 2);
    assert_eq!(value["totals"]["user_prompts"], 2);
    // Prices per million tokens: gpt-5 1.25 input and write, 0.125 read, 10 output; and
    // claude-sonnet-4 3 input, 15 output.
    // c1 (gpt-5): new 2000, write 2000, read 6000, output 500: 2500 + 2500 + 750 + 5000.
    // c2 (claude-sonnet-4, subagent): new 1000, output 100: 3000 + 1500.
    // Session b (gpt-5): new 1000, read 3000, output 200: 1250 + 375 + 2000.
    assert!(close(&value["totals"]["cost_usd"], 0.018875), "{value}");
    assert!(close(&value["main"]["cost_usd"], 0.014375), "{value}");
    assert_eq!(value["subagents"]["requests"], 1);
    assert!(close(&value["subagents"]["cost_usd"], 0.0045), "{value}");
    let types: Vec<(&str, u64)> = value["token_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["tokens"].as_u64().unwrap()))
        .collect();
    let want = [
        ("new input", 4000),
        ("cache write", 2000),
        ("cache read", 9000),
        ("output", 800),
    ];
    assert_eq!(types, want);
    let sessions: Vec<(&str, u64, u64)> = value["top_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let count = |key: &str| s[key].as_u64().unwrap();
            (
                s["session"].as_str().unwrap(),
                count("requests"),
                count("prompts"),
            )
        })
        .collect();
    assert_eq!(sessions, [("aaaa1111", 2, 1), ("bbbb2222", 1, 1)]);
    let tool = &value["tools"][0];
    assert_eq!(tool["name"], "bash");
    assert_eq!((&tool["calls"], &tool["errors"]), (&json!(1), &json!(1)));
    // 8 characters.
    assert_eq!(tool["est_result_tokens"], 2);
}

#[test]
fn prints_no_content_and_no_path_and_reads_the_dir_option() {
    let tmp = TempDir::new();
    let state = tmp.0.join("other/session-state");
    fixture(&state);
    let mut json = command(&tmp.0, &JSON);
    json.arg("--dir").arg(&state);
    let json = stdout(&json.output().unwrap());
    let mut text = command(&tmp.0, &["--agent", "copilot-cli", "--days", ALL_DAYS]);
    text.arg("--dir").arg(&state);
    let text = stdout(&text.output().unwrap());
    for output in [&json, &text] {
        assert!(
            !output.contains(SECRET) && !output.contains("/w/"),
            "{output}"
        );
        assert!(!output.contains("sess-0000"), "{output}");
    }
    assert!(text.contains("requests: 3"), "{text}");
    let mut project = command(&tmp.0, &JSON);
    project.args(["--project", "beta", "--dir"]).arg(&state);
    assert_eq!(json_of(project)["totals"]["requests"], 1);
}

#[test]
fn copilot_home_moves_the_logs_and_no_logs_name_it() {
    let tmp = TempDir::new();
    let out = command(&tmp.0, &["--agent", "copilot-cli"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("no log directory exists: use --dir or set COPILOT_HOME"),
        "{error}"
    );
    fixture(&tmp.0.join("moved/session-state"));
    let mut moved = command(&tmp.0, &JSON);
    moved.env("COPILOT_HOME", tmp.0.join("moved"));
    assert_eq!(json_of(moved)["totals"]["requests"], 3);
}
