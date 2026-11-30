//! Prompts, tools, quota, filters and output of the Codex logs. All data here is invented.

use serde_json::{Value, json};

use super::tests::{collect, collect_with, line, meta, record, turn, used};
use crate::meter::collect::Filter;
use crate::meter::time::parse_utc_ms;
use crate::meter::{LogFormat, summarize, to_json, to_text};
use crate::price::Prices;
use crate::setup::Agent;

const SECRET: &str = "SECRET-MARKER-c0de";

fn event(kind: &str) -> Value {
    line("event_msg", json!({"type": kind, "message": SECRET}))
}

fn item(kind: &str) -> Value {
    line(
        "event_msg",
        json!({"type": "item_completed", "item": {"type": kind, "content": SECRET}}),
    )
}

fn response(payload: Value) -> Value {
    line("response_item", payload)
}

fn source(id: &str, source: Value) -> Value {
    line("session_meta", json!({"id": id, "source": source}))
}

/// A `token_count` line with only a rate limit snapshot.
fn limits(time: &str, id: &str, used_percent: f64) -> Value {
    let mut value = line(
        "event_msg",
        json!({"type": "token_count", "info": null, "rate_limits": {
            "limit_id": id, "plan_type": "plus",
            "primary": {"used_percent": used_percent, "window_minutes": 300,
                "resets_at": 1_767_225_601},
            "secondary": null}}),
    );
    value["timestamp"] = json!(time);
    value
}

fn report(files: &[&[Value]]) -> (Value, String) {
    let summary = summarize(&collect(files), &Prices::default());
    let json = serde_json::from_str(&to_json(&summary).unwrap()).unwrap();
    (json, to_text(&summary))
}

#[test]
fn each_agent_with_a_log_reader_has_a_format() {
    assert_eq!(
        Agent::ALL.map(LogFormat::of),
        [Some(LogFormat::ClaudeCode), Some(LogFormat::Codex), None]
    );
}

#[test]
fn both_kinds_of_prompt_events_count() {
    let injected = response(json!({"type": "message", "role": "user",
        "content": [{"type": "input_text", "text": SECRET}]}));
    let legacy = [meta("a"), event("user_message"), injected.clone()];
    let paged = [
        meta("b"),
        item("UserMessage"),
        item("UserMessage"),
        item("AgentMessage"),
        injected,
    ];
    let records = collect(&[&legacy, &paged]);
    assert_eq!(records.prompts.get("a"), Some(&1));
    assert_eq!(records.prompts.get("b"), Some(&2));
}

#[test]
fn a_subagent_file_has_no_user_prompt() {
    let spawned = source("a", json!({"subagent": {"other": "x"}}));
    let internal = source("b", json!({"internal": "memory"}));
    let other = source("c", json!({"custom": "x"}));
    let text = source("d", json!("subagent"));
    let files = [spawned, internal, other, text].map(|first| {
        let id = first["payload"]["id"].as_str().unwrap().to_owned();
        // A copied parent meta does not change the identity.
        vec![
            first,
            meta("parent"),
            event("user_message"),
            item("UserMessage"),
            record(&id, &format!("r-{id}"), used(1, 0, 0, 1)),
        ]
    });
    let files: Vec<&[Value]> = files.iter().map(Vec::as_slice).collect();
    let records = collect(&files);
    let mut sides: Vec<_> = records
        .requests()
        .map(|r| (r.session.as_str(), r.subagent))
        .collect();
    sides.sort();
    assert_eq!(
        sides,
        [("a", true), ("b", true), ("c", false), ("d", false)]
    );
    let mut prompts: Vec<_> = records.prompts.keys().map(String::as_str).collect();
    prompts.sort_unstable();
    assert_eq!(prompts, ["c", "d"]);
}

#[test]
fn tool_calls_and_outputs_count_with_no_error_numbers() {
    let call = |kind: &str, id: &str, name: &str| {
        response(json!({"type": kind, "call_id": id, "name": name, "arguments": SECRET}))
    };
    let output = |kind: &str, id: &str, output: Value| {
        response(json!({"type": kind, "call_id": id, "output": output}))
    };
    let lines = [
        meta("a"),
        call("function_call", "c1", "shell"),
        call("function_call", "c1", "shell"),
        call("custom_tool_call", "c2", "apply_patch"),
        response(json!({"type": "local_shell_call", "call_id": "c3", "action": {}})),
        response(json!({"type": "local_shell_call", "call_id": null, "action": {}})),
        output("function_call_output", "c1", json!("x".repeat(40))),
        output(
            "custom_tool_call_output",
            "c2",
            json!([{"type": "input_text", "text": "x".repeat(8)}, {"type": "input_image"},
                   {"type": "input_text", "text": "ábcd"}]),
        ),
    ];
    let records = collect(&[&lines]);
    assert_eq!(records.tool_uses.len(), 3);
    assert_eq!(records.tool_results.len(), 2);
    let (json, text) = report(&[&lines]);
    assert_eq!(
        json["tools"],
        json!([
            {"name": "shell", "calls": 1, "errors": null, "est_result_tokens": 10},
            {"name": "apply_patch", "calls": 1, "errors": null, "est_result_tokens": 3},
            {"name": "local_shell", "calls": 1, "errors": null, "est_result_tokens": 0},
        ])
    );
    assert_eq!(json["failure_loops"], Value::Null);
    assert!(text.contains("failure loops: -"), "{text}");
    let row = text.lines().find(|l| l.starts_with("shell")).unwrap();
    let cells: Vec<_> = row.split_whitespace().collect();
    assert_eq!(cells, ["shell", "1", "-", "10"]);
    assert!(!text.contains(SECRET) && !json.to_string().contains(SECRET));
}

#[test]
fn the_report_has_the_codex_token_types_costs_and_note() {
    let (json, text) = report(&[&[
        meta("a"),
        turn("gpt-6.2-sol"),
        record("a", "r1", used(200_000, 100_000, 40_000, 10_000)),
    ]]);
    let types: Vec<_> = json["token_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["tokens"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        types,
        [
            ("new input", 60_000),
            ("cache write", 40_000),
            ("cache read", 100_000),
            ("output", 10_000),
        ]
    );
    // 0.12 + 0.10 + 0.01 + 0.10.
    let cost = json["totals"]["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.33).abs() < 1e-9, "{cost}");
    assert_eq!(
        json["note"],
        "Costs are API list price estimates, also for a ChatGPT plan. Cache writes use the \
         30 minute price. Token counts of tool results are estimates. The Codex logs do not \
         record a failed tool call."
    );
    assert!(!text.contains("1 h write"), "{text}");
    assert!(!text.contains("quota"), "{text}");
    assert!(json.get("quota").is_none() && json.get("compressed_files").is_none());
}

#[test]
fn the_newest_quota_of_each_limit_shows() {
    let first = [
        meta("a"),
        limits("2026-11-20T12:00:00Z", "codex", 40.0),
        limits("2026-11-20T11:00:00Z", "codex", 90.0),
    ];
    let second = [
        meta("b"),
        limits("2026-11-19T10:00:00Z", "other\u{1b}", 5.0),
        line(
            "event_msg",
            json!({"type": "token_count", "info": null, "rate_limits":
                {"limit_id": "empty", "primary": null, "secondary": null}}),
        ),
    ];
    let (json, text) = report(&[&first, &second]);
    assert_eq!(
        json["quota"],
        json!([
            {"limit": "codex", "plan": "plus", "observed_at": 1_795_176_000,
             "windows": [{"window": "primary", "used_percent": 40.0, "window_minutes": 300,
                          "resets_at": 1_767_225_601}]},
            {"limit": "other", "plan": "plus", "observed_at": 1_795_082_400,
             "windows": [{"window": "primary", "used_percent": 5.0, "window_minutes": 300,
                          "resets_at": 1_767_225_601}]},
        ])
    );
    for part in [
        "quota (observed 2026-11-20T12:00:00Z)",
        "limit: codex, plan: plus",
        "40.0%",
        "300",
        "2026-01-01T00:00:01Z",
    ] {
        assert!(text.contains(part), "{part} not in {text}");
    }
}

#[test]
fn a_quota_window_can_have_no_length_and_no_reset_time() {
    let (json, text) = report(&[&[line(
        "event_msg",
        json!({"type": "token_count", "info": null, "rate_limits":
            {"limit_id": null, "plan_type": null, "primary": null,
             "secondary": {"used_percent": 1.5, "window_minutes": null, "resets_at": null}}}),
    )]]);
    assert_eq!(json["quota"][0]["limit"], "unknown");
    assert_eq!(json["quota"][0]["plan"], Value::Null);
    assert_eq!(
        json["quota"][0]["windows"],
        json!([{"window": "secondary", "used_percent": 1.5, "window_minutes": null,
                "resets_at": null}])
    );
    assert!(text.contains("limit: unknown, plan: unknown"), "{text}");
}

#[test]
fn the_quota_has_a_limit_on_the_number_of_limits() {
    let lines: Vec<Value> = (0..20)
        .map(|n| limits("2026-11-20T12:00:00Z", &format!("l{n:02}"), 1.0))
        .collect();
    let (json, _) = report(&[&lines]);
    assert_eq!(json["quota"].as_array().unwrap().len(), 16);
}

#[test]
fn the_filters_apply_to_the_counts_and_not_to_the_quota() {
    let at = |mut value: Value, time: &str| {
        value["timestamp"] = json!(time);
        value
    };
    let moved = line(
        "turn_context",
        json!({"model": "gpt-5", "cwd": "/work/beta"}),
    );
    let file = [
        meta("a"),
        // The directory of the session meta applies.
        record("a", "r1", used(1, 0, 0, 0)),
        at(record("a", "r2", used(2, 0, 0, 0)), "2026-10-01T00:00:00Z"),
        at(event("user_message"), "2026-10-01T00:00:00Z"),
        limits("2026-10-01T00:00:00Z", "codex", 7.0),
        moved,
        record("a", "r3", used(3, 0, 0, 0)),
        event("user_message"),
    ];
    let inputs = |project: &str| {
        let filter = Filter {
            since_ms: parse_utc_ms("2026-11-01T00:00:00Z").unwrap(),
            project: Some(project.to_owned()),
        };
        let records = collect_with(filter, &[&file]);
        let summary = summarize(&records, &Prices::default());
        assert!(to_json(&summary).unwrap().contains("\"quota\""));
        let inputs: Vec<_> = records.requests().map(|r| r.tokens.0[0]).collect();
        (inputs, records.prompts.values().sum::<u64>())
    };
    assert_eq!(inputs("alpha"), (vec![1], 0));
    assert_eq!(inputs("beta"), (vec![3], 1));
    assert_eq!(inputs("nowhere"), (vec![], 0));
}
