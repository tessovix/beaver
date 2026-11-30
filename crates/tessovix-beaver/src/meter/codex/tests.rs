//! Token usage of the Codex logs. All data here is invented.

use serde_json::{Value, json};

use crate::meter::LogFormat;
use crate::meter::collect::{Collector, ENTRY_CAP, Filter, Records};
use crate::meter::parse::Tokens;
use crate::meter::tests::{TS, jsonl};

pub(super) fn line(kind: &str, payload: Value) -> Value {
    json!({"timestamp": TS, "ordinal": 1, "type": kind, "payload": payload})
}

pub(super) fn meta(id: &str) -> Value {
    line(
        "session_meta",
        json!({"id": id, "cwd": "/work/alpha", "source": "cli"}),
    )
}

pub(super) fn turn(model: &str) -> Value {
    line("turn_context", json!({"model": model}))
}

/// A usage object of Codex: `input` includes `cached` and `write`.
pub(super) fn used(input: u64, cached: u64, write: u64, output: u64) -> Value {
    json!({"input_tokens": input, "cached_input_tokens": cached,
        "cache_write_input_tokens": write, "output_tokens": output,
        "reasoning_output_tokens": output / 2, "total_tokens": input + output})
}

pub(super) fn record(thread: &str, response: &str, usage: Value) -> Value {
    line(
        "token_usage_record",
        json!({"thread_id": thread, "response_id": response, "usage": usage}),
    )
}

pub(super) fn token_count(total: &Value, last: &Value) -> Value {
    line(
        "event_msg",
        json!({"type": "token_count", "rate_limits": null,
            "info": {"total_token_usage": total, "last_token_usage": last}}),
    )
}

pub(super) fn collect_with(filter: Filter, files: &[&[Value]]) -> Records {
    let mut collector = Collector::new(filter, ENTRY_CAP).format(LogFormat::Codex);
    for file in files {
        collector.add_file(jsonl(file).as_bytes());
    }
    collector.finish()
}

pub(super) fn collect(files: &[&[Value]]) -> Records {
    collect_with(Filter::default(), files)
}

/// (session, tokens) of each request, in a fixed order.
fn requests(records: &Records) -> Vec<(String, [u64; 5])> {
    let mut all: Vec<_> = records
        .requests()
        .map(|r| (r.session.clone(), r.tokens.0))
        .collect();
    all.sort();
    all
}

fn rows(expected: &[(&str, [u64; 5])]) -> Vec<(String, [u64; 5])> {
    expected
        .iter()
        .map(|(s, t)| ((*s).to_owned(), *t))
        .collect()
}

#[test]
fn a_record_is_one_request_and_counts_one_time() {
    let usage = used(1000, 600, 100, 50);
    let records = collect(&[&[
        meta("a"),
        turn("gpt-6.2-sol"),
        record("a", "r1", usage.clone()),
        record("a", "r1", usage.clone()),
        token_count(&usage, &usage),
    ]]);
    // New input 300, write 100, read 600. Reasoning is part of the output.
    assert_eq!(requests(&records), rows(&[("a", [300, 100, 0, 600, 50])]));
    let request = records.requests().next().unwrap();
    assert_eq!(request.model, "gpt-6.2-sol");
    assert!(!request.subagent);
    assert_eq!(records.skipped_lines, 0);
}

#[test]
fn input_without_a_write_count_or_below_its_parts_is_safe() {
    let no_write = json!({"input_tokens": 10, "cached_input_tokens": 4, "output_tokens": 2});
    let too_small = used(5, 4, 3, 1);
    let records = collect(&[&[
        meta("a"),
        record("a", "r1", no_write),
        record("a", "r2", too_small),
    ]]);
    assert_eq!(
        requests(&records),
        rows(&[("a", [0, 3, 0, 4, 1]), ("a", [6, 0, 0, 4, 2])])
    );
}

#[test]
fn the_model_comes_from_the_latest_turn_context() {
    let records = collect(&[&[
        meta("a"),
        record("a", "r1", used(1, 0, 0, 0)),
        turn("gpt-5"),
        record("a", "r2", used(2, 0, 0, 0)),
        turn("bad\u{1b}[2Jmodel\n"),
        record("a", "r3", used(3, 0, 0, 0)),
    ]]);
    let mut models: Vec<_> = records
        .requests()
        .map(|r| (r.tokens.0[0], r.model.as_str()))
        .collect();
    models.sort();
    assert_eq!(models, [(1, "unknown"), (2, "gpt-5"), (3, "bad[2Jmodel")]);
}

#[test]
fn a_copied_record_of_a_parent_does_not_count_in_the_fork() {
    let first = record("parent", "r1", used(10, 0, 0, 1));
    let parent = [meta("parent"), first.clone()];
    let child = [
        meta("child"),
        meta("parent"),
        first,
        record("child", "r2", used(20, 0, 0, 2)),
    ];
    let alone = collect(&[&child]);
    assert_eq!(requests(&alone), rows(&[("child", [20, 0, 0, 0, 2])]));
    let both = collect(&[&child, &parent]);
    assert_eq!(
        requests(&both),
        rows(&[("child", [20, 0, 0, 0, 2]), ("parent", [10, 0, 0, 0, 1]),])
    );
}

#[test]
fn old_logs_count_the_change_of_the_total() {
    let first = used(100, 40, 0, 10);
    let second = used(300, 140, 20, 35);
    let full = json!({"input_tokens": 0, "output_tokens": 0, "total_tokens": 272_000});
    let none = line(
        "event_msg",
        json!({"type": "token_count", "info": null, "rate_limits": null}),
    );
    let records = collect(&[&[
        meta("a"),
        none,
        token_count(&first, &first),
        // A repeated event.
        token_count(&first, &first),
        token_count(&second, &used(200, 100, 20, 25)),
        // A lower total: the last usage counts.
        token_count(&used(50, 0, 0, 5), &used(40, 0, 0, 4)),
        // The synthetic event of a full context window.
        token_count(&full, &json!({"total_tokens": 271_945})),
        // The total starts again from zero.
        token_count(&used(70, 10, 0, 7), &used(70, 10, 0, 7)),
    ]]);
    assert_eq!(
        requests(&records),
        rows(&[
            ("a", [40, 0, 0, 0, 4]),
            ("a", [60, 0, 0, 10, 7]),
            ("a", [60, 0, 0, 40, 10]),
            ("a", [80, 20, 0, 100, 25]),
        ])
    );
}

#[test]
fn one_lower_counter_selects_the_last_usage() {
    let records = collect(&[&[
        meta("a"),
        token_count(&used(100, 50, 0, 10), &used(100, 50, 0, 10)),
        // Only the cached count is lower.
        token_count(&used(200, 40, 0, 20), &used(30, 5, 0, 3)),
    ]]);
    assert_eq!(
        requests(&records),
        rows(&[("a", [25, 0, 0, 5, 3]), ("a", [50, 0, 0, 50, 10])])
    );
}

#[test]
fn copied_old_events_count_one_time() {
    let first = token_count(&used(100, 0, 0, 10), &used(100, 0, 0, 10));
    let second = token_count(&used(300, 0, 0, 30), &used(200, 0, 0, 20));
    let parent = [meta("parent"), first.clone(), second.clone()];
    let fork = [
        meta("child"),
        meta("parent"),
        first,
        second,
        // The change from the copied total, not from zero.
        token_count(&used(600, 0, 0, 60), &used(300, 0, 0, 30)),
    ];
    let records = collect(&[&parent, &fork]);
    assert_eq!(
        requests(&records),
        rows(&[
            ("child", [300, 0, 0, 0, 30]),
            ("parent", [100, 0, 0, 0, 10]),
            ("parent", [200, 0, 0, 0, 20]),
        ])
    );
}

#[test]
fn a_file_with_old_events_and_records_counts_each_request_one_time() {
    let one = used(100, 0, 0, 10);
    let two = used(200, 0, 0, 20);
    let records = collect(&[&[
        meta("a"),
        token_count(&one, &one),
        record("a", "r2", two.clone()),
        token_count(&used(300, 0, 0, 30), &two),
        record("a", "r3", one.clone()),
        token_count(&used(400, 0, 0, 40), &one),
    ]]);
    assert_eq!(
        requests(&records),
        rows(&[
            ("a", [100, 0, 0, 0, 10]),
            ("a", [100, 0, 0, 0, 10]),
            ("a", [200, 0, 0, 0, 20]),
        ])
    );
}

#[test]
fn a_copied_record_also_stops_the_count_of_old_events() {
    let usage = used(100, 0, 0, 10);
    let records = collect(&[&[
        meta("child"),
        record("parent", "r1", usage.clone()),
        token_count(&usage, &usage),
    ]]);
    assert_eq!(records.requests().count(), 0);
}

#[test]
fn the_next_file_starts_with_no_state() {
    let usage = used(100, 0, 0, 10);
    let first = [meta("a"), turn("gpt-5"), record("a", "r1", usage.clone())];
    let second = [token_count(&usage, &usage)];
    let records = collect(&[&first, &second]);
    let old = records.requests().find(|r| r.session == "unknown").unwrap();
    assert_eq!(old.model, "unknown");
    assert_eq!(old.tokens, Tokens([100, 0, 0, 0, 10]));
}

#[test]
fn bad_lines_are_counted_and_unknown_types_are_ignored() {
    let mut no_time = record("a", "r1", used(1, 0, 0, 1));
    no_time["timestamp"] = json!("yesterday");
    let records = collect(&[&[
        meta("a"),
        no_time,
        line("token_usage_record", json!({"thread_id": "a"})),
        line("compacted", json!({"message": "x"})),
        line("event_msg", json!({"type": "agent_message"})),
        json!({"type": "future_type"}),
        record("a", "r2", used(1, 0, 0, 1)),
    ]]);
    assert_eq!(records.skipped_lines, 2);
    assert_eq!(records.requests().count(), 1);
    let mut collector = Collector::new(Filter::default(), ENTRY_CAP).format(LogFormat::Codex);
    collector.add_file(&b"not json\n{\"type\":\n"[..]);
    assert_eq!(collector.finish().skipped_lines, 2);
}
