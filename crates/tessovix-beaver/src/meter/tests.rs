//! Input rules of the meter. All data here is invented.

use serde_json::{Value, json};

use super::collect::{Collector, ENTRY_CAP, Filter, MAX_LINE_BYTES, Records};
use super::parse::Tokens;
use super::time::parse_utc_ms;

/// The time of all invented lines, unless a test gives a different one.
pub(super) const TS: &str = "2026-11-20T10:00:00.000Z";

/// An assistant line with one usage block.
pub(super) fn assistant(session: &str, id: &str, model: &str, usage: Value) -> Value {
    json!({
        "type": "assistant", "sessionId": session, "requestId": format!("req-{id}"),
        "timestamp": TS, "cwd": "/work/alpha", "isSidechain": false,
        "message": {"id": id, "model": model, "usage": usage, "content": []}
    })
}

/// An assistant line that calls one tool.
pub(super) fn tool_use(session: &str, id: &str, name: &str) -> Value {
    json!({
        "type": "assistant", "sessionId": session, "timestamp": TS, "cwd": "/work/alpha",
        "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": {}}]}
    })
}

/// A user line with one tool result.
pub(super) fn tool_result(session: &str, id: &str, is_error: bool, content: Value) -> Value {
    user(
        session,
        json!([{"type": "tool_result", "tool_use_id": id, "is_error": is_error,
                "content": content}]),
    )
}

/// A user line with the given message content.
pub(super) fn user(session: &str, content: Value) -> Value {
    json!({
        "type": "user", "sessionId": session, "timestamp": TS, "cwd": "/work/alpha",
        "message": {"role": "user", "content": content}
    })
}

pub(super) fn usage(input: u64, output: u64) -> Value {
    json!({"input_tokens": input, "output_tokens": output})
}

pub(super) fn jsonl(lines: &[Value]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

pub(super) fn collect_with(filter: Filter, cap: usize, files: &[&str]) -> Records {
    let mut collector = Collector::new(filter, cap);
    for text in files {
        collector.add_file(text.as_bytes());
    }
    collector.finish()
}

pub(super) fn collect(lines: &[Value]) -> Records {
    collect_with(Filter::default(), ENTRY_CAP, &[&jsonl(lines)])
}

#[test]
fn timestamps_are_parsed_as_utc() {
    assert_eq!(parse_utc_ms("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_utc_ms("2000-03-01T00:00:00Z"), Some(951_868_800_000));
    assert_eq!(
        parse_utc_ms("2026-01-01T00:00:01.5Z"),
        Some(1_767_225_601_500)
    );
    assert_eq!(
        parse_utc_ms("2026-01-01T00:00:01.123456+00:00"),
        Some(1_767_225_601_123)
    );
    for bad in [
        "",
        "2026-01-01",
        "2026-13-01T00:00:00Z",
        "2026-01-01T24:00:00Z",
        "2026-01-01T00:00:00",
        "2026-01-01T00:00:00+07:00",
        "2026-01-01T00:00:00.Z",
        "+026-01-01T00:00:00Z",
        "20é6-01-01T00:00:00Z",
    ] {
        assert_eq!(parse_utc_ms(bad), None, "{bad}");
    }
}

#[test]
fn one_request_on_many_lines_counts_one_time() {
    let records = collect(&[
        assistant("s1", "m1", "claude-sonnet-5-5", usage(10, 1)),
        assistant("s1", "m1", "claude-sonnet-5-5", usage(10, 50)),
        assistant("s1", "m1", "claude-sonnet-5-5", usage(10, 7)),
        assistant("s1", "m2", "claude-sonnet-5-5", usage(3, 4)),
    ]);
    let mut outputs: Vec<_> = records.requests().map(|r| r.tokens).collect();
    outputs.sort_by_key(|t| t.0);
    assert_eq!(
        outputs,
        [Tokens([3, 0, 0, 0, 4]), Tokens([10, 0, 0, 0, 50])]
    );
}

#[test]
fn a_tie_keeps_the_later_line() {
    let records = collect(&[
        assistant("s1", "m1", "claude-sonnet-5-5", usage(10, 5)),
        assistant("s1", "m1", "claude-sonnet-5-5", usage(99, 5)),
    ]);
    let kept: Vec<_> = records.requests().map(|r| r.tokens.0[0]).collect();
    assert_eq!(kept, [99]);
}

#[test]
fn cache_writes_use_the_split_and_fall_back_to_five_minutes() {
    let split = json!({"input_tokens": 1, "cache_read_input_tokens": 2, "output_tokens": 3,
        "cache_creation_input_tokens": 9,
        "cache_creation": {"ephemeral_5m_input_tokens": 4, "ephemeral_1h_input_tokens": 5}});
    let flat = json!({"cache_creation_input_tokens": 9});
    let one = collect(&[assistant("s1", "m1", "x", split)]);
    assert_eq!(
        one.requests().next().map(|r| r.tokens),
        Some(Tokens([1, 4, 5, 2, 3]))
    );
    let two = collect(&[assistant("s1", "m1", "x", flat)]);
    assert_eq!(
        two.requests().next().map(|r| r.tokens),
        Some(Tokens([0, 9, 0, 0, 0]))
    );
}

#[test]
fn a_model_in_angle_brackets_is_not_a_request() {
    let records = collect(&[assistant("s1", "m1", "<synthetic>", usage(1, 1))]);
    assert_eq!(records.requests().count(), 0);
    assert_eq!(records.skipped_lines, 0);
}

#[test]
fn only_real_user_prompts_count() {
    let mut meta = user("s1", json!("meta text"));
    meta["isMeta"] = json!(true);
    let mut side = user("s1", json!("agent text"));
    side["isSidechain"] = json!(true);
    let records = collect(&[
        user("s1", json!("typed text")),
        user("s1", json!([{"type": "text", "text": "block text"}])),
        user("s1", json!([{"type": "image"}])),
        user(
            "s1",
            json!([{"type": "text", "text": "x"},
                   {"type": "tool_result", "tool_use_id": "t1", "content": "y"}]),
        ),
        meta,
        side,
    ]);
    assert_eq!(records.prompts.get("s1"), Some(&2));
}

#[test]
fn tool_calls_and_results_count_one_time() {
    let blocks = json!([{"type": "text", "text": "12345678"}, {"type": "image"},
                        {"type": "text", "text": "ábcd"}]);
    let records = collect(&[
        tool_use("s1", "t1", "Bash"),
        tool_use("s1", "t1", "Bash"),
        tool_result("s1", "t1", true, blocks.clone()),
        tool_result("s1", "t1", true, blocks),
    ]);
    assert_eq!(records.tool_uses.len(), 1);
    assert_eq!(records.tool_results.len(), 1);
    let result = records.tool_results.get("t1").unwrap();
    assert_eq!((result.is_error, result.chars), (true, 12));
}

#[test]
fn three_failures_in_a_row_are_one_loop() {
    let fail = |id: &str| tool_result("s1", id, true, json!("no"));
    let ok = |id: &str| tool_result("s1", id, false, json!("yes"));
    // A run of 4 counts one time. A success ends a run. A run of 2 does not count.
    let first = jsonl(&[
        fail("a"),
        fail("b"),
        fail("b"),
        fail("c"),
        fail("d"),
        ok("e"),
        fail("f"),
        fail("g"),
        ok("h"),
        fail("i"),
        fail("j"),
    ]);
    // A run does not continue into the next file.
    let second = jsonl(&[fail("k"), fail("l"), fail("m")]);
    let records = collect_with(Filter::default(), ENTRY_CAP, &[&first, &second]);
    assert_eq!(records.failure_loops, 2);
}

#[test]
fn bad_and_too_long_lines_are_counted_and_skipped() {
    let mut no_time = assistant("s1", "m9", "x", usage(1, 1));
    no_time["timestamp"] = json!("yesterday");
    let good = assistant("s1", "m1", "x", usage(1, 1)).to_string();
    let mut long = assistant("s1", "m2", "x", usage(1, 1)).to_string();
    long.push_str(&" ".repeat(MAX_LINE_BYTES));
    let mut exact = assistant("s1", "m3", "x", usage(1, 1)).to_string();
    exact.push_str(&" ".repeat(MAX_LINE_BYTES - exact.len()));
    let text = format!(
        "not json\n\n{{\"type\":\n{long}\n{no_time}\n{{\"type\":\"summary\"}}\n{exact}\n{good}"
    );
    let records = collect_with(Filter::default(), ENTRY_CAP, &[&text]);
    assert_eq!(records.skipped_lines, 4);
    assert_eq!(records.requests().count(), 2);
    assert_eq!(records.files_read, 1);
}

#[test]
fn the_window_and_the_project_filter_apply_to_all_counts() {
    let mut old = assistant("s1", "m1", "x", usage(1, 1));
    old["timestamp"] = json!("2026-10-01T00:00:00Z");
    let mut old_prompt = user("s1", json!("old"));
    old_prompt["timestamp"] = json!("2026-10-01T00:00:00Z");
    let mut old_use = tool_use("s1", "t1", "Read");
    old_use["timestamp"] = json!("2026-10-01T00:00:00Z");
    let mut other = assistant("s2", "m2", "x", usage(1, 1));
    other["cwd"] = json!("/work/beta");
    let mut no_cwd = user("s3", json!("no directory"));
    no_cwd.as_object_mut().unwrap().remove("cwd");
    let text = jsonl(&[
        old,
        old_prompt,
        old_use,
        other,
        no_cwd,
        tool_result("s1", "t1", false, json!("late")),
        assistant("s1", "m3", "x", usage(1, 1)),
    ]);
    let filter = Filter {
        since_ms: parse_utc_ms("2026-11-01T00:00:00Z").unwrap(),
        project: Some("alpha".to_owned()),
    };
    let records = collect_with(filter, ENTRY_CAP, &[&text]);
    assert_eq!(records.requests().count(), 1);
    assert!(records.prompts.is_empty());
    // The call is outside the window. Its name stays known for the result inside the window.
    let call = records.tool_uses.get("t1").unwrap();
    assert_eq!((call.name.as_str(), call.counted), ("Read", false));
    assert_eq!(records.tool_results.len(), 1);
}

#[test]
fn the_cap_stops_new_entries() {
    let text = jsonl(&[
        assistant("s1", "m1", "x", usage(1, 1)),
        assistant("s1", "m2", "x", usage(1, 1)),
        assistant("s1", "m1", "x", usage(1, 8)),
    ]);
    let records = collect_with(Filter::default(), 1, &[&text]);
    assert!(records.cap_reached);
    let outputs: Vec<_> = records.requests().map(|r| r.tokens.0[4]).collect();
    assert_eq!(outputs, [8]);
    assert!(!collect(&[]).cap_reached);
}

#[test]
fn names_from_the_logs_lose_control_characters() {
    let records = collect(&[assistant("s1", "m1", "bad\u{1b}[2Jmodel\n", usage(1, 1))]);
    assert_eq!(
        records.requests().next().map(|r| r.model.as_str()),
        Some("bad[2Jmodel")
    );
}

/// One file with one line of request `m1`: the session, the time, the output tokens, and whether
/// the line is in a subagent file.
fn copy_file(session: &str, time: &str, output: u64, subagent: bool) -> String {
    let mut line = assistant(session, "m1", "claude-sonnet-5-5", usage(10, output));
    line["timestamp"] = json!(time);
    line["isSidechain"] = json!(subagent);
    jsonl(&[line])
}

/// The kept request of two files, read in both orders. Both orders must give the same request.
fn kept_in_both_orders(a: &str, b: &str) -> (String, bool, u64) {
    let kept = |files: [&str; 2]| {
        let records = collect_with(Filter::default(), ENTRY_CAP, &files);
        let all: Vec<_> = records.requests().collect();
        assert_eq!(all.len(), 1);
        (all[0].session.clone(), all[0].subagent, all[0].ts_ms)
    };
    let (first, second) = (kept([a, b]), kept([b, a]));
    assert_eq!(first, second, "the order of the files changed the result");
    (first.0, first.1, first.2)
}

#[test]
fn a_main_line_beats_its_copy_in_a_subagent_file_in_any_order() {
    // Same request, same output. The subagent file holds a copy of the main line.
    let main = copy_file("s1", "2026-11-16T15:13:46Z", 5, false);
    let copy = copy_file("s1", "2026-11-16T15:13:46Z", 5, true);
    assert!(!kept_in_both_orders(&main, &copy).1);
}

#[test]
fn more_output_wins_before_the_main_line_rule() {
    // The subagent copy is a later, larger line of the same message: it has more output.
    let main = copy_file("s1", "2026-11-16T15:13:46Z", 5, false);
    let larger = copy_file("s1", "2026-11-16T15:13:46Z", 9, true);
    assert!(kept_in_both_orders(&main, &larger).1);
}

#[test]
fn the_earliest_time_wins_before_the_session_id() {
    // The copy has the lower session id "a" but a later time. The original of session "b" wins.
    let original = copy_file("b", "2026-11-16T15:13:46Z", 5, false);
    let copy = copy_file("a", "2026-11-16T15:14:46Z", 5, false);
    let (session, _, ts_ms) = kept_in_both_orders(&original, &copy);
    assert_eq!(session, "b");
    // 2026-11-16 15:13:46 UTC in ms (20773 days * 86400 + 15*3600 + 13*60 + 46, checked with date).
    assert_eq!(ts_ms, 1_794_842_026_000);
}

#[test]
fn on_the_same_time_the_lower_session_id_wins() {
    let x = copy_file("x", "2026-11-16T15:13:46Z", 5, false);
    let y = copy_file("y", "2026-11-16T15:13:46Z", 5, false);
    assert_eq!(kept_in_both_orders(&x, &y).0, "x");
}
