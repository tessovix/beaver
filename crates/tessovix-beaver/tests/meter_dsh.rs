//! `beaver meter --agent deepseek-harness` reads only the session logs of DeepSeek Harness. All
//! data here is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use serde_json::{Value, json};

const SECRET: &str = "SECRET-MARKER-d5b2";
/// A window that holds the invented lines on each date of the test run.
const ALL_DAYS: &str = "100000";
/// Friday 2026-11-20T10:00:00Z: the first moment after a peak.
const OFF_PEAK: u64 = 1_795_168_800_000;
/// The same day at 02:00:00Z: a peak hour.
const PEAK: u64 = OFF_PEAK - 8 * 3_600_000;
const MILLION: u64 = 1_000_000;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-dsh-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn header(id: &str, origin: Option<&str>) -> Value {
    let mut line = json!({"type": "session", "version": 4, "id": id, "createdAt": OFF_PEAK,
        "cwd": format!("/w/{SECRET}"), "isSeeded": false, "delegationDepth": 0});
    if let Some(origin) = origin {
        line["origin"] = json!(origin);
    }
    line
}

fn event(kind: &str, seq: u64, time: u64, data: Value) -> Value {
    json!({"type": kind, "seq": seq, "time": time, "data": data})
}

fn reply(seq: u64, time: u64, id: &str, model: &str, usage: Value) -> Value {
    let data = json!({"message": {"id": id, "content": SECRET,
        "source": {"model": model, "provider": "deepseek-official"}}, "usage": usage});
    event("assistant/message", seq, time, data)
}

fn user(seq: u64, id: &str) -> Value {
    let data = json!({"id": id, "content": SECRET, "source": {"kind": "user"}});
    event("user/message", seq, OFF_PEAK, data)
}

/// The events that a fork copies.
fn shared() -> Vec<Value> {
    let usage = json!({"inputTokens": MILLION, "outputTokens": MILLION,
        "cacheReadTokens": MILLION, "cacheWriteTokens": MILLION, "reasoningTokens": 500});
    let call = json!({"callId": "c1", "name": "bash", "arguments": SECRET});
    let result = json!({"message": {"toolCallId": "c1", "isError": true,
        "content": [{"type": "text", "text": SECRET}]}});
    let compaction = json!({"model": "deepseek-flash", "provider": "deepseek-official",
        "summary": SECRET, "usage": {"inputTokens": MILLION, "outputTokens": 0}});
    vec![
        user(1, "u1"),
        reply(2, OFF_PEAK, "m1", "deepseek-v4-pro", usage),
        event("tool/call", 3, OFF_PEAK, call),
        event("tool/result", 4, OFF_PEAK, result),
        event("compaction/summary", 5, OFF_PEAK, compaction),
    ]
}

fn jsonl(lines: &[Value]) -> Vec<u8> {
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    text.into_bytes()
}

/// One zstd frame for each two lines.
fn frames(lines: &[Value]) -> Vec<u8> {
    lines
        .chunks(2)
        .flat_map(|part| compress_to_vec(jsonl(part).as_slice(), CompressionLevel::Fastest))
        .collect()
}

fn write(path: &Path, data: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

/// A `sessions` directory with a session, a fork with a truncated end, and a subagent.
fn fixture(sessions: &Path) {
    let output = |tokens: u64| json!({"inputTokens": 0, "outputTokens": tokens});
    let mut parent = vec![header("session-0000-aaaa1111", None)];
    parent.extend(shared());
    let dir = sessions.join("project/a-parent");
    write(&dir.join("session.v4.jsonl.zstd"), &frames(&parent));
    // Older versions and other files. The meter must not read them.
    let old = [
        header("session-0000-eeee5555", None),
        reply(1, OFF_PEAK, "old", "deepseek-v4-pro", output(9 * MILLION)),
    ];
    write(&dir.join("session.jsonl"), &jsonl(&old));
    write(&dir.join("session.v3.jsonl.zstd"), &frames(&old));
    write(&dir.join("notes.jsonl"), &jsonl(&old));
    write(&dir.join("session.v9.jsonl.zst"), &frames(&old));

    let mut fork = vec![header("session-0000-bbbb2222", None)];
    fork.extend(shared());
    let peak = json!({"inputTokens": MILLION, "outputTokens": MILLION});
    fork.extend([user(6, "u2"), reply(7, PEAK, "m2", "deepseek-flash", peak)]);
    // The header is alone in the first frame, so the pairs of lines stay the same.
    let mut data = frames(&fork);
    let lost = [reply(
        8,
        OFF_PEAK,
        "lost",
        "deepseek-flash",
        output(MILLION),
    )];
    let tail = frames(&lost);
    data.extend_from_slice(&tail[..tail.len() - 4]);
    write(
        &sessions.join("project/b-fork/session.v4.jsonl.zstd"),
        &data,
    );

    let child = [
        header("session-0000-cccc3333", Some("subagent")),
        user(1, "u3"),
        reply(2, OFF_PEAK, "m3", "deepseek-v4-flash", output(MILLION)),
    ];
    write(
        &sessions.join("other/c-child/session.v4.jsonl"),
        &jsonl(&child),
    );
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
        .env("DSH_HOME", home.join("dsh"));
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

const JSON: [&str; 5] = ["--agent", "deepseek-harness", "--days", ALL_DAYS, "--json"];

fn close(value: &Value, want: f64) -> bool {
    (value.as_f64().unwrap() - want).abs() < 1e-9
}

#[test]
fn reports_tokens_peak_cost_tools_prompts_and_subagents() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join("dsh/sessions"));
    let value = json_of(command(&tmp.0, &JSON));
    // The fork has a truncated end: its good lines count, and the file counts as unreadable.
    assert_eq!(value["files_read"], 2);
    assert_eq!(value["unreadable_files"], 1);
    assert_eq!(value["skipped_lines"], 0);
    assert!(value.get("compressed_files").is_none());
    assert_eq!(value["totals"]["requests"], 4);
    assert_eq!(value["totals"]["sessions"], 3);
    assert_eq!(value["totals"]["user_prompts"], 2);
    // m1 off-peak 0.66 + 0.66 + 0.022 + 1.98 = 3.322. Compaction 0.15. m2 in the peak
    // 2 x (0.15 + 0.60) = 1.50. m3 off-peak 0.60.
    assert!(close(&value["totals"]["cost_usd"], 5.572), "{value}");
    assert_eq!(value["main"]["requests"], 3);
    assert_eq!(value["subagents"]["requests"], 1);
    assert!(close(&value["subagents"]["cost_usd"], 0.60), "{value}");
    let types: Vec<(&str, u64)> = value["token_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["tokens"].as_u64().unwrap()))
        .collect();
    let want = [
        ("new input", 3 * MILLION),
        ("cache write", MILLION),
        ("cache read", MILLION),
        ("output", 3 * MILLION),
    ];
    assert_eq!(types, want);
    // Cache read over 3 million new input, 1 million write and 1 million read.
    assert!(close(&value["cache_hit_share"], 0.2), "{value}");
    let sessions: Vec<(&str, u64)> = value["top_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["session"].as_str().unwrap(),
                s["requests"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        sessions,
        [("aaaa1111", 2), ("bbbb2222", 1), ("cccc3333", 1)]
    );
    let tool = &value["tools"][0];
    assert_eq!(tool["name"], "bash");
    assert_eq!((&tool["calls"], &tool["errors"]), (&json!(1), &json!(1)));
    assert_eq!(value["failure_loops"], 0);
}

#[test]
fn prints_no_content_and_no_path() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join("dsh/sessions"));
    let json = stdout(&command(&tmp.0, &JSON).output().unwrap());
    let args = ["--agent", "dsh", "--days", ALL_DAYS];
    let out = command(&tmp.0, &args).output().unwrap();
    let text = stdout(&out);
    let errors = String::from_utf8_lossy(&out.stderr);
    for output in [json.as_str(), text.as_str(), &errors] {
        assert!(
            !output.contains(SECRET) && !output.contains("/w/"),
            "{output}"
        );
        assert!(!output.contains("session-0000"), "{output}");
    }
    assert!(text.contains("requests: 4"), "{text}");
    assert!(
        text.contains("unreadable files or directories: 1"),
        "{text}"
    );
}

#[test]
fn uses_the_home_directory_when_dsh_home_is_blank_and_reads_the_dir_option() {
    let tmp = TempDir::new();
    fixture(&tmp.0.join(".dsh/sessions"));
    for blank in ["", "  "] {
        let mut defaults = command(&tmp.0, &JSON);
        defaults.env("DSH_HOME", blank);
        assert_eq!(json_of(defaults)["totals"]["requests"], 4, "{blank:?}");
    }
    let mut only = command(&tmp.0, &JSON);
    only.arg("--dir").arg(tmp.0.join(".dsh/sessions/other"));
    assert_eq!(json_of(only)["totals"]["requests"], 1);
}

#[test]
fn fails_with_a_message_that_names_dsh_home() {
    let tmp = TempDir::new();
    let out = command(&tmp.0, &["--agent", "deepseek-harness"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("no log directory exists: use --dir or set DSH_HOME"),
        "{error}"
    );
}
