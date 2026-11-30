//! Input rules of the Command Code logs. All data here is invented.

use serde_json::{Value, json};

use super::is_log;
use crate::meter::collect::{Collector, ENTRY_CAP, Filter, Records};
use crate::meter::tests::{TS, jsonl};
use crate::meter::{LogFormat, summarize};
use crate::price::Prices;

fn header(id: &str) -> Value {
    json!({"type": "session", "version": 3, "id": id, "timestamp": TS, "cwd": "/work/alpha"})
}

fn message(id: &str, role: &str, content: Value, meta: Value) -> Value {
    json!({"type": "message", "id": id, "parentId": null, "timestamp": TS,
        "message": {"role": role, "content": content, "meta": meta}})
}

/// An assistant line with a usage block.
fn reply(id: &str, usage: Value) -> Value {
    let mut line = message(id, "assistant", json!([]), json!({}));
    line["usage"] = usage;
    line["model"] = json!("claude-sonnet-4");
    line
}

fn collect_files(cap: usize, files: &[&[Value]]) -> Records {
    let mut collector = Collector::new(Filter::default(), cap).format(LogFormat::CommandCode);
    for lines in files {
        collector.add_file(jsonl(lines).as_bytes());
    }
    collector.finish()
}

fn collect(lines: &[Value]) -> Records {
    collect_files(ENTRY_CAP, &[lines])
}

fn tokens(usage: Value) -> [u64; 5] {
    let records = collect(&[header("s"), reply("m", usage)]);
    records.requests().next().unwrap().tokens.0
}

#[test]
fn the_input_includes_the_cache_tokens() {
    let usage = json!({"inputTokens": 1000, "cacheReadTokens": 600, "cacheWriteTokens": 300,
        "cacheWriteTokens1h": 100, "outputTokens": 7});
    assert_eq!(tokens(usage), [100, 200, 100, 600, 7]);
    // A cache count that is larger than its whole does not go below zero.
    let bad = json!({"inputTokens": 10, "cacheReadTokens": 20, "cacheWriteTokens": 5,
        "cacheWriteTokens1h": 50});
    assert_eq!(tokens(bad), [0, 0, 5, 20, 0]);
    assert_eq!(
        tokens(json!({"inputTokens": 4, "outputTokens": 2})),
        [4, 0, 0, 0, 2]
    );
}

#[test]
fn only_a_cost_above_zero_is_a_recorded_cost() {
    let cost = |value: Value| {
        let usage = json!({"inputTokens": 1, "costUsd": value});
        let records = collect(&[header("s"), reply("m", usage)]);
        records.requests().next().unwrap().recorded_cost
    };
    assert_eq!(cost(json!(0.25)), Some(0.25));
    for bad in [json!(0), json!(-1.5), json!("2"), json!(null)] {
        assert_eq!(cost(bad.clone()), None, "{bad}");
    }
}

#[test]
fn only_messages_of_the_user_are_prompts() {
    let say = |id: &str, meta: Value| message(id, "user", json!("go"), meta);
    let mut lines = vec![
        header("s"),
        say("p1", json!({})),
        say("p2", json!({"source": "keyboard", "isMeta": false})),
        message(
            "p3",
            "user",
            json!([{"type": "text", "text": "go"}]),
            json!({}),
        ),
    ];
    for (n, meta) in [
        json!({"isMeta": true}),
        json!({"isSummary": true}),
        json!({"isAutomated": true}),
        json!({"source": "tool"}),
        json!({"source": "final_turn"}),
        json!({"source": "stop_hook"}),
        json!({"source": "branch-summary"}),
        json!({"source": "model"}),
        json!({"source": "mod:anything"}),
    ]
    .into_iter()
    .enumerate()
    {
        lines.push(say(&format!("x{n}"), meta));
    }
    // A tool result, a different role and a line without text are no prompts.
    let result = json!([{"type": "text", "text": "r"},
        {"type": "tool_result", "tool_use_id": "t", "content": []}]);
    lines.push(message("r", "user", result, json!({})));
    lines.push(message("y", "system", json!("go"), json!({})));
    lines.push(message("e", "user", json!([]), json!({})));
    assert_eq!(collect(&lines).prompts.get("s"), Some(&3));
}

#[test]
fn a_copy_in_a_fork_counts_one_time_and_stays_with_the_first_session() {
    let lines = |session: &str| {
        let mut call = reply("m1", json!({"inputTokens": 5, "outputTokens": 1}));
        call["message"]["content"] = json!([{"type": "tool_use", "id": "t1", "name": "read"}]);
        [
            header(session),
            message("p1", "user", json!("go"), json!({})),
            call,
            message(
                "r1",
                "tool",
                json!([{"type": "tool_result", "tool_use_id": "t1",
                    "content": [{"type": "text", "text": "12345678"}]}]),
                json!({}),
            ),
        ]
    };
    let mut copy = lines("fork");
    // A copy with more output tokens does not replace the first one.
    copy[2]["usage"]["outputTokens"] = json!(99);
    let records = collect_files(ENTRY_CAP, &[&lines("parent"), &copy]);
    let requests: Vec<_> = records.requests().collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        (requests[0].session.as_str(), requests[0].tokens.0[4]),
        ("parent", 1)
    );
    assert_eq!(records.prompts.values().sum::<u64>(), 1);
    assert_eq!(records.tool_uses.len(), 1);
    assert_eq!(records.tool_results["t1"].chars, 8);
}

#[test]
fn an_entry_id_with_a_different_time_is_a_different_request_and_prompt() {
    let mut later = reply("m1", json!({"inputTokens": 2}));
    later["timestamp"] = json!("2026-11-20T10:00:01.000Z");
    let mut prompt = message("p1", "user", json!("go"), json!({}));
    let first = prompt.clone();
    prompt["timestamp"] = later["timestamp"].clone();
    let lines = [
        header("s"),
        reply("m1", json!({"inputTokens": 1})),
        later,
        first,
        prompt,
    ];
    let records = collect(&lines);
    assert_eq!(records.requests().count(), 2);
    assert_eq!(records.prompts.get("s"), Some(&2));
}

#[test]
fn the_set_of_prompt_ids_has_a_limit() {
    let prompt = |id: &str| message(id, "user", json!("go"), json!({}));
    let lines = [header("s"), prompt("a"), prompt("b"), prompt("a")];
    let records = collect_files(1, &[&lines]);
    assert_eq!(records.prompts.get("s"), Some(&1));
    assert!(records.cap_reached);
}

#[test]
fn other_lines_are_ignored_and_bad_lines_are_counted() {
    let mut no_time = reply("m", json!({"inputTokens": 1}));
    no_time["timestamp"] = json!("yesterday");
    let lines = [
        json!({"type": "compaction", "id": "c", "usage": {"inputTokens": 5}}),
        no_time,
        // A line before the header, and a reply with no id.
        message("p", "user", json!("go"), json!({})),
        json!({"type": "message", "timestamp": TS, "usage": {"inputTokens": 3},
            "message": {"role": "assistant", "content": []}}),
    ];
    let records = collect(&lines);
    assert_eq!(records.skipped_lines, 1);
    assert_eq!(records.requests().count(), 0);
    assert_eq!(records.prompts.get("unknown"), Some(&1));
}

#[test]
fn the_report_shows_no_failure_and_no_subagent() {
    let usage = json!({"inputTokens": 10});
    let records = collect(&[header("session-0123456789"), reply("m", usage)]);
    let summary = summarize(&records, &Prices::default());
    let json = serde_json::to_value(&summary).unwrap();
    assert_eq!(json["failure_loops"], Value::Null);
    assert_eq!(json["subagents"]["requests"], 0);
    assert_eq!(json["top_sessions"][0]["session"], "23456789");
    assert!(summary.note.contains("Command Code"));
}

#[test]
fn checkpoint_and_prompt_files_are_not_session_logs() {
    for name in ["a.jsonl", "checkpoints.jsonl", "a.prompts.v2.jsonl"] {
        assert!(is_log(name.as_bytes()), "{name}");
    }
    for name in [
        "a.checkpoints.jsonl",
        "a.prompts.jsonl",
        "a.json",
        "a.jsonl.zst",
    ] {
        assert!(!is_log(name.as_bytes()), "{name}");
    }
}
