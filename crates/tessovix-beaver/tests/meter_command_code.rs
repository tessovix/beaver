//! `beaver meter --agent command-code` reads only the Command Code session logs. All data here
//! is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const SECRET: &str = "SECRET-MARKER-cc01";
/// A window that holds the invented lines on each date of the test run.
const ALL_DAYS: &str = "100000";
const TIME: &str = "2026-11-20T10:00:00.000Z";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-cmdc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn header(id: &str, cwd: &str) -> Value {
    json!({"type": "session", "version": 3, "id": id, "timestamp": TIME,
        "cwd": format!("/w/{cwd}/{SECRET}")})
}

fn message(id: &str, role: &str, content: Value) -> Value {
    json!({"type": "message", "id": id, "parentId": null, "timestamp": TIME,
        "message": {"role": role, "content": content, "meta": {"note": SECRET}}})
}

fn reply(id: &str, model: &str, usage: Value, content: Value) -> Value {
    let mut line = message(id, "assistant", content);
    line["model"] = json!(model);
    line["usage"] = usage;
    line
}

/// The lines that a fork copies: a prompt, a request with a tool call, and the result.
fn shared() -> Vec<Value> {
    let usage = json!({"inputTokens": 1000, "cacheReadTokens": 600, "cacheWriteTokens": 300,
        "cacheWriteTokens1h": 100, "outputTokens": 10, "costUsd": 77});
    let call = json!([{"type": "text", "text": SECRET},
        {"type": "tool_use", "id": "t1", "name": "shell", "input": {"command": SECRET}}]);
    let result = json!([{"type": "tool_result", "tool_use_id": "t1",
        "content": [{"type": "text", "text": SECRET}]}]);
    vec![
        message("p1", "user", json!(SECRET)),
        reply("m1", "claude-sonnet-4", usage, call),
        message("r1", "user", result),
    ]
}

fn write(path: &Path, lines: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(path, text).unwrap();
}

/// A `projects` directory with a session, a fork of it and files that the meter must not read.
fn fixture(projects: &Path) {
    let mut parent = vec![header("session-0000-aaaa1111", "alpha")];
    parent.extend(shared());
    write(&projects.join("p/a-parent.jsonl"), &parent);
    let mut fork = vec![header("session-0000-bbbb2222", "beta")];
    fork.extend(shared());
    let recorded = json!({"inputTokens": 50, "outputTokens": 5, "costUsd": 0.5});
    fork.extend([
        message("p2", "user", json!([{"type": "text", "text": SECRET}])),
        reply("m2", "own-model", recorded, json!([])),
        reply("m3", "free-model", json!({"inputTokens": 7}), json!([])),
    ]);
    write(&projects.join("p/deep/b-fork.jsonl"), &fork);
    let other = [
        header("session-0000-cccc3333", "alpha"),
        reply(
            "m9",
            "claude-sonnet-4",
            json!({"inputTokens": 999}),
            json!([]),
        ),
    ];
    for name in ["p/x.checkpoints.jsonl", "p/x.prompts.jsonl", "p/x.json"] {
        write(&projects.join(name), &other);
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

const JSON: [&str; 5] = ["--agent", "command-code", "--days", ALL_DAYS, "--json"];

fn close(value: &Value, want: f64) -> bool {
    (value.as_f64().unwrap() - want).abs() < 1e-9
}

#[test]
fn reports_tokens_cost_tools_and_prompts_of_the_home_directory() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join(".commandcode/projects"));
    let value = json_of(command(&tmp.0, &JSON));
    assert_eq!(value["files_read"], 2);
    assert_eq!(value["skipped_lines"], 0);
    assert_eq!(value["totals"]["requests"], 3);
    assert_eq!(value["totals"]["sessions"], 2);
    assert_eq!(value["totals"]["user_prompts"], 2);
    // m1: 100 x 3 + 200 x 3.75 + 100 x 6 + 600 x 0.30 + 10 x 15 = 1980 per million. m2 adds the
    // recorded 0.5. m1 has a Beaver price, so its recorded cost does not count.
    assert!(close(&value["totals"]["cost_usd"], 0.50198), "{value}");
    assert!(close(&value["recorded_cost_usd"], 0.5), "{value}");
    assert!(close(&value["main"]["cost_usd"], 0.50198), "{value}");
    assert_eq!(value["subagents"]["requests"], 0);
    let types: Vec<(&str, u64)> = value["token_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["tokens"].as_u64().unwrap()))
        .collect();
    let want = [
        ("new input", 157),
        ("5 min write", 200),
        ("1 h write", 100),
        ("cache read", 600),
        ("output", 15),
    ];
    assert_eq!(types, want);
    let split: f64 = value["token_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["cost_usd"].as_f64().unwrap())
        .sum();
    assert!((split - 0.00198).abs() < 1e-9, "{split}");
    assert_eq!(value["unpriced_models"], json!(["free-model"]));
    let own = &value["models"][0];
    assert_eq!(own["model"], "own-model");
    assert!(close(&own["cost_usd"], 0.5));
    // The fork has the higher cost. The copied request stays with the parent.
    let sessions = &value["top_sessions"];
    assert_eq!(sessions[0]["session"], "bbbb2222");
    assert!(close(&sessions[0]["cost_usd"], 0.5));
    assert_eq!(sessions[1]["session"], "aaaa1111");
    assert_eq!(sessions[1]["requests"], 1);
    assert_eq!(sessions[1]["prompts"], 1);
    let tool = &value["tools"][0];
    assert_eq!(
        (tool["name"].as_str(), tool["calls"].as_u64()),
        (Some("shell"), Some(1))
    );
    assert_eq!(tool["errors"], Value::Null);
    // 18 characters.
    assert_eq!(tool["est_result_tokens"], 4);
    assert_eq!(value["failure_loops"], Value::Null);
}

#[test]
fn prints_no_content_and_no_path() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join(".commandcode/projects"));
    let json = stdout(&command(&tmp.0, &JSON).output().unwrap());
    let args = ["--agent", "command-code", "--days", ALL_DAYS];
    let text = stdout(&command(&tmp.0, &args).output().unwrap());
    for output in [&json, &text] {
        assert!(
            !output.contains(SECRET) && !output.contains("/w/"),
            "{output}"
        );
        assert!(!output.contains("session-0000"), "{output}");
    }
    for part in [
        "requests: 3",
        "Cost that the agent recorded (no split by type): $0.5000",
        "models with no price: free-model",
        "failure loops: -",
        "The logs mark no subagent and no failed tool call.",
    ] {
        assert!(text.contains(part), "{part} not in {text}");
    }
}

#[test]
fn the_project_filter_and_the_dir_option_select_the_sessions() {
    let tmp = TempDir::new();
    let projects = tmp.0.join("elsewhere");
    fixture(&projects);
    let mut alpha = command(&tmp.0, &JSON);
    alpha
        .arg("--dir")
        .arg(&projects)
        .args(["--project", "alpha"]);
    let value = json_of(alpha);
    assert_eq!(value["totals"]["requests"], 1);
    assert!(value.get("recorded_cost_usd").is_none());
}

#[test]
fn fails_with_a_message_that_names_only_the_dir_option() {
    let tmp = TempDir::new();
    let out = command(&tmp.0, &["--agent", "command-code"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("no log directory exists: use --dir"),
        "{error}"
    );
    assert!(!error.contains(" or set "), "{error}");
}
