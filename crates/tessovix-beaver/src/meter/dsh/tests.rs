//! Input rules of the DeepSeek Harness logs. All data here is invented.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{newest, version};
use crate::meter::collect::{Collector, ENTRY_CAP, Filter, Records};
use crate::meter::tests::jsonl;
use crate::meter::{LogFormat, summarize};
use crate::price::{Prices, Seller};

/// 2026-11-20T10:00:00Z.
const TIME: u64 = 1_795_168_800_000;

fn header(id: &str, extra: Value) -> Value {
    let mut line = json!({"type": "session", "version": 4, "id": id, "createdAt": TIME,
        "cwd": "/work/alpha", "isSeeded": false, "delegationDepth": 0});
    for (key, value) in extra.as_object().unwrap() {
        line[key] = value.clone();
    }
    line
}

fn event(kind: &str, seq: u64, data: Value) -> Value {
    json!({"type": kind, "seq": seq, "time": TIME + seq, "data": data})
}

fn reply(seq: u64, id: &str, usage: Value) -> Value {
    event(
        "assistant/message",
        seq,
        json!({"message": {"id": id,
            "source": {"model": "deepseek-v4-pro", "provider": "deepseek"}}, "usage": usage}),
    )
}

fn user(seq: u64, id: &str, kind: &str) -> Value {
    let data = json!({"id": id, "content": "go", "source": {"kind": kind}});
    event("user/message", seq, data)
}

fn result(seq: u64, id: &str, is_error: bool) -> Value {
    event(
        "tool/result",
        seq,
        json!({"message": {"toolCallId": id, "isError": is_error,
            "content": [{"type": "text", "text": "1234"}, {"type": "text", "text": "5678"}]}}),
    )
}

fn collect(files: &[&[Value]]) -> Records {
    let mut collector =
        Collector::new(Filter::default(), ENTRY_CAP).format(LogFormat::DeepSeekHarness);
    for lines in files {
        collector.add_file(jsonl(lines).as_bytes());
    }
    collector.finish()
}

#[test]
fn the_input_excludes_the_cache_and_the_output_includes_the_reasoning() {
    let usage = json!({"inputTokens": 100, "outputTokens": 50, "cacheReadTokens": 600,
        "cacheWriteTokens": 30, "reasoningTokens": 20});
    let records = collect(&[&[header("session-a", json!({})), reply(1, "m", usage)]]);
    let request = records.requests().next().unwrap();
    assert_eq!(request.tokens.0, [100, 30, 0, 600, 50]);
    assert_eq!(request.model, "deepseek-v4-pro");
    assert_eq!(request.ts_ms, TIME + 1);
    assert!(!request.subagent);
}

#[test]
fn a_message_without_usage_and_an_attempt_are_no_requests() {
    let records = collect(&[&[
        header("session-a", json!({})),
        event(
            "assistant/message",
            1,
            json!({"message": {"id": "m", "source": {}}}),
        ),
        event("assistant/attempt", 2, json!({"usage": {"inputTokens": 5}})),
        event("compaction/summary", 3, json!({"model": "deepseek-flash"})),
    ]]);
    assert_eq!(records.requests().count(), 0);
    assert_eq!(records.skipped_lines, 0);
}

#[test]
fn a_fork_copy_counts_one_time_and_each_compaction_is_a_request() {
    let usage = json!({"inputTokens": 10, "outputTokens": 1});
    let compaction = |seq| {
        let data = json!({"model": "deepseek-flash", "usage": {"inputTokens": 7}});
        event("compaction/summary", seq, data)
    };
    let copied = [
        user(1, "u1", "user"),
        reply(2, "m1", usage.clone()),
        compaction(3),
    ];
    let file = |session: &str, more: &[Value]| {
        let mut lines = vec![header(session, json!({"parentSession": "session-a"}))];
        lines.extend(copied.iter().cloned());
        lines.extend(more.iter().cloned());
        lines
    };
    let parent = file("session-a", &[compaction(4)]);
    let fork = file("session-b", &[reply(5, "m2", usage), user(6, "u2", "user")]);
    let records = collect(&[&parent, &fork]);
    let mut seen: Vec<_> = records
        .requests()
        .map(|r| (r.session.clone(), r.tokens.0[0]))
        .collect();
    seen.sort();
    let want = [
        ("session-a", 7),
        ("session-a", 7),
        ("session-a", 10),
        ("session-b", 10),
    ];
    assert_eq!(seen, want.map(|(s, n)| (s.to_owned(), n)));
    assert_eq!(records.prompts.get("session-a"), Some(&1));
    assert_eq!(records.prompts.get("session-b"), Some(&1));
}

#[test]
fn a_subagent_has_requests_and_no_prompts() {
    for extra in [json!({"origin": "subagent"}), json!({"delegationDepth": 2})] {
        let records = collect(&[&[
            header("session-s", extra.clone()),
            user(1, "u", "user"),
            reply(2, "m", json!({"inputTokens": 1})),
        ]]);
        assert!(records.requests().next().unwrap().subagent, "{extra}");
        assert!(records.prompts.is_empty(), "{extra}");
    }
    let records = collect(&[&[
        header("session-m", json!({"origin": "fork"})),
        user(1, "u", "user"),
        user(2, "v", "system"),
    ]]);
    assert_eq!(records.prompts.get("session-m"), Some(&1));
}

#[test]
fn tool_failures_count_and_make_a_loop() {
    let call = |seq, id: &str| event("tool/call", seq, json!({"callId": id, "name": "bash"}));
    let mut lines = vec![header("session-a", json!({}))];
    for (n, failed) in [true, true, true, false].into_iter().enumerate() {
        let id = format!("c{n}");
        lines.push(call(n as u64, &id));
        lines.push(result(n as u64, &id, failed));
    }
    let records = collect(&[&lines]);
    let json = serde_json::to_value(summarize(&records, &Prices::default())).unwrap();
    assert_eq!(json["failure_loops"], 1);
    assert_eq!(json["tools"][0]["name"], "bash");
    assert_eq!(json["tools"][0]["calls"], 4);
    assert_eq!(json["tools"][0]["errors"], 3);
    // Four results of 8 characters.
    assert_eq!(json["tools"][0]["est_result_tokens"], 8);
    assert_eq!(json["token_types"].as_array().unwrap().len(), 4);
}

#[test]
fn a_counted_event_without_time_or_sequence_is_a_bad_line() {
    let mut no_time = reply(1, "m", json!({"inputTokens": 1}));
    no_time.as_object_mut().unwrap().remove("time");
    let mut no_seq = event(
        "compaction/summary",
        2,
        json!({"usage": {"inputTokens": 1}}),
    );
    no_seq.as_object_mut().unwrap().remove("seq");
    let other = json!({"type": "session/note"});
    let records = collect(&[&[no_time, no_seq, other]]);
    assert_eq!(records.skipped_lines, 2);
    assert_eq!(records.requests().count(), 0);
}

#[test]
fn only_session_log_names_have_a_version() {
    for (name, want) in [
        ("session.jsonl", 0),
        ("session.jsonl.zstd", 0),
        ("session.v4.jsonl", 4),
        ("session.v12.jsonl.zstd", 12),
    ] {
        assert_eq!(version(name.as_bytes()), Some(want), "{name}");
    }
    for name in [
        "session.v.jsonl",
        "session.v+4.jsonl",
        "session.4.jsonl",
        "session.v4.json",
        "session.v4.jsonl.zst",
        "session.v4.jsonl.bak",
        "sessions.jsonl",
        "old-session.jsonl",
        "session.v99999999999999999999.jsonl",
    ] {
        assert_eq!(version(name.as_bytes()), None, "{name}");
    }
}

#[test]
fn the_highest_version_of_each_directory_wins() {
    let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
    let files = paths(&[
        "/r/a/session.jsonl",
        "/r/a/session.v10.jsonl.zstd",
        "/r/a/session.v9.jsonl",
        "/r/b/session.v2.jsonl",
        "/r/b/session.v2.jsonl.zstd",
        "/r/c/session.jsonl.zstd",
        "/r/c/other.jsonl",
    ]);
    assert_eq!(
        newest(files),
        paths(&[
            "/r/a/session.v10.jsonl.zstd",
            "/r/b/session.v2.jsonl",
            "/r/c/session.jsonl.zstd",
        ])
    );
}

/// The seller of one request with `source` on a reply, or `data` on a compaction.
fn seller_of(line: Value) -> Option<&'static Seller> {
    let records = collect(&[&[header("session-a", json!({})), line]]);
    records.requests().next().unwrap().seller
}

#[test]
fn a_reply_names_its_seller_in_the_message_source() {
    let line = |source: Value| {
        let message = json!({"id": "m", "source": source});
        let data = json!({"message": message, "usage": {"inputTokens": 1},
            "provider": "deepseek-official"});
        event("assistant/message", 1, data)
    };
    for id in ["deepseek", "deepseek-official"] {
        let source = json!({"model": "deepseek-v4-pro", "provider": id});
        assert_eq!(seller_of(line(source)), Seller::from_id(id), "{id}");
        assert!(Seller::from_id(id).is_some(), "{id}");
    }
    for source in [
        json!({"model": "deepseek-v4-pro", "provider": "alibaba-cn"}),
        json!({"model": "deepseek-v4-pro", "provider": "openrouter"}),
        json!({"model": "deepseek-v4-pro", "provider": 7}),
        // The `provider` of the event data is only for a compaction.
        json!({"model": "deepseek-v4-pro"}),
    ] {
        assert_eq!(seller_of(line(source.clone())), None, "{source}");
    }
}

#[test]
fn a_compaction_names_its_seller_in_the_data() {
    let line = |mut data: Value| {
        data["model"] = json!("deepseek-flash");
        data["usage"] = json!({"inputTokens": 1});
        event("compaction/summary", 1, data)
    };
    let official = Seller::from_id("deepseek-official");
    let named = json!({"provider": "deepseek-official"});
    assert_eq!(seller_of(line(named)), official);
    for data in [json!({"provider": "openrouter"}), json!({})] {
        assert_eq!(seller_of(line(data.clone())), None, "{data}");
    }
}
