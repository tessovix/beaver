//! Input rules of the GitHub Copilot CLI logs. All data here is invented.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{is_log, session_logs};
use crate::meter::collect::{Collector, ENTRY_CAP, Filter, Records};
use crate::meter::tests::{TS, jsonl};
use crate::meter::{LogFormat, parse::Request};

fn event(kind: &str, id: &str, data: Value) -> Value {
    json!({"type": kind, "data": data, "id": id, "timestamp": TS, "parentId": null})
}

fn start(model: &str) -> Value {
    event(
        "session.start",
        "e0",
        json!({"sessionId": "sess-0001", "copilotVersion": "1.0.0",
            "context": {"cwd": "/work/alpha"}, "selectedModel": model}),
    )
}

fn record(id: &str, data: Value) -> Value {
    event("session.usage_record", id, data)
}

fn shutdown(id: &str, model: &str, input: u64) -> Value {
    event(
        "session.shutdown",
        id,
        json!({"modelMetrics": {model: {"requests": {"count": 2},
            "usage": {"inputTokens": input, "outputTokens": 3}}}}),
    )
}

fn collect(lines: &[Value]) -> Records {
    let mut collector = Collector::new(Filter::default(), ENTRY_CAP).format(LogFormat::CopilotCli);
    collector.add_file(jsonl(lines).as_bytes());
    collector.finish()
}

fn requests(records: &Records) -> Vec<&Request> {
    let mut all: Vec<_> = records.requests().collect();
    all.sort_by(|a, b| a.model.cmp(&b.model));
    all
}

#[test]
fn only_events_files_in_a_session_directory_are_logs() {
    assert!(is_log(b"events.jsonl"));
    assert!(!is_log(b"x.jsonl"));
    assert!(!is_log(b"events.jsonl.bak"));
    let files = [
        "/c/session-state/s1/events.jsonl",
        "/c/session-state/s1/files/events.jsonl",
    ];
    let kept = session_logs(files.iter().map(PathBuf::from).collect());
    assert_eq!(kept, [PathBuf::from(files[0])]);
}

#[test]
fn the_input_includes_the_cache_tokens_in_both_nestings() {
    let flat = json!({"apiCallId": "a1", "model": "gpt-5", "inputTokens": 1000,
        "outputTokens": 40, "cacheReadTokens": 600, "cacheWriteTokens": 300,
        "reasoningTokens": 20});
    let nested = json!({"usage": {"apiCallId": "a2", "model": "gpt-4.1", "inputTokens": 10,
        "outputTokens": 1, "cacheReadTokens": 20}});
    let records = collect(&[start("x"), record("e1", flat), record("e2", nested)]);
    let all = requests(&records);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].model, "gpt-4.1");
    // A cache count larger than the input does not go below zero.
    assert_eq!(all[0].tokens.0, [0, 0, 0, 20, 1]);
    assert_eq!(all[1].model, "gpt-5");
    assert_eq!(all[1].tokens.0, [100, 300, 0, 600, 40]);
    assert_eq!(all[1].session, "sess-0001");
}

#[test]
fn a_record_with_no_model_takes_the_next_message_else_the_session_model() {
    let usage = json!({"inputTokens": 5});
    let lines = [
        start("session-model"),
        record("e1", usage.clone()),
        event("assistant.message", "e2", json!({"model": "reply-model"})),
        record("e3", usage.clone()),
        event(
            "session.model_change",
            "e4",
            json!({"newModel": "changed-model"}),
        ),
        record("e5", usage),
    ];
    let records = collect(&lines);
    let models: Vec<_> = requests(&records).iter().map(|r| r.model.clone()).collect();
    // e5 replaces e3 as the waiting record. e3 then uses the latest session model.
    assert_eq!(models, ["changed-model", "changed-model", "reply-model"]);
}

#[test]
fn shutdown_totals_count_only_in_a_file_with_no_usage_record() {
    let only = collect(&[
        start("m"),
        shutdown("s1", "gpt-5", 7),
        shutdown("s2", "gpt-5", 9),
    ]);
    let inputs: Vec<_> = requests(&only).iter().map(|r| r.tokens.0[0]).collect();
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs.iter().sum::<u64>(), 16);
    let usage = json!({"apiCallId": "a1", "model": "gpt-5", "inputTokens": 1});
    // A shutdown before or after a usage record does not count.
    let mixed = collect(&[
        start("m"),
        shutdown("s1", "gpt-5", 7),
        record("e1", usage),
        shutdown("s2", "gpt-5", 9),
    ]);
    assert_eq!(requests(&mixed).len(), 1);
}

#[test]
fn prompts_skip_notifications_and_subagents() {
    let user = |id: &str, data: Value| event("user.message", id, data);
    let lines = [
        start("m"),
        user("u1", json!({"content": "hello"})),
        user("u2", json!({"content": "again", "source": "user"})),
        user(
            "u3",
            json!({"content": " <system_notification>x</system_notification> "}),
        ),
        user("u4", json!({"content": "task", "source": "agent-explore"})),
        user("u5", json!({"content": "task", "parentToolCallId": "t9"})),
        user(
            "u6",
            json!({"content": "<system_notification>x</system_notification> and text"}),
        ),
    ];
    let records = collect(&lines);
    assert_eq!(records.prompts.get("sess-0001"), Some(&3));
}

#[test]
fn tools_take_the_name_of_the_start_or_of_the_message() {
    let lines = [
        start("m"),
        event(
            "assistant.message",
            "e1",
            json!({"toolRequests": [{"toolCallId": "t1", "name": "view"}]}),
        ),
        event(
            "tool.execution_start",
            "e2",
            json!({"toolCallId": "t2", "toolName": "bash"}),
        ),
        event(
            "tool.execution_complete",
            "e3",
            json!({"toolCallId": "t2", "success": false, "result": {"content": "abcd"}}),
        ),
        event(
            "tool.execution_complete",
            "e4",
            json!({"toolCallId": "t1", "success": true}),
        ),
    ];
    let records = collect(&lines);
    assert_eq!(records.tool_uses["t1"].name, "view");
    assert_eq!(records.tool_uses["t2"].name, "bash");
    assert!(records.tool_results["t2"].is_error);
    assert_eq!(records.tool_results["t2"].chars, 4);
    assert!(!records.tool_results["t1"].is_error);
}

#[test]
fn a_broken_line_and_a_record_with_no_key_are_skipped() {
    let mut text = jsonl(&[start("m"), record("", json!({"inputTokens": 1}))]);
    text.push_str("{\"type\": \"session.usage_rec");
    let mut collector = Collector::new(Filter::default(), ENTRY_CAP).format(LogFormat::CopilotCli);
    collector.add_file(text.as_bytes());
    let records = collector.finish();
    assert_eq!(records.skipped_lines, 2);
    assert_eq!(records.requests().count(), 0);
}
