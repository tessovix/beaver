//! Parts of the cost breakdown. All data here is invented.

use serde_json::{Value, json};

use super::super::collect::{Collector, ENTRY_CAP, Filter, Records};
use super::super::format::LogFormat;
use super::super::render::to_json as summary_json;
use super::super::summary::summarize;
use super::super::tests::{TS, jsonl};
use super::{Breakdown, breakdown, to_json, to_text};
use crate::price::Prices;

// Sonnet 4: input 3, 5 minute write 3.75, cache read 0.30, output 15 (USD for 1M tokens).
const MODEL: &str = "claude-sonnet-4";
const SECRET_PATH: &str = "/work/SECRET-PATH-9d1e/file.rs";

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

/// A request line with the tool calls `calls`: (id, name, input).
fn request(id: &str, input: u64, output: u64, calls: &[(&str, &str, Value)]) -> Value {
    let blocks: Vec<Value> = calls
        .iter()
        .map(
            |(id, name, input)| json!({"type": "tool_use", "id": id, "name": name, "input": input}),
        )
        .collect();
    json!({
        "type": "assistant", "sessionId": "s1", "requestId": format!("req-{id}"),
        "timestamp": TS, "cwd": "/work/alpha",
        "message": {"id": id, "model": MODEL, "content": blocks,
                    "usage": {"input_tokens": input, "output_tokens": output}}
    })
}

fn read<'a>(id: &'a str, path: &str, offset: Option<u64>) -> (&'a str, &'static str, Value) {
    (id, "Read", json!({"file_path": path, "offset": offset}))
}

fn result(id: &str, chars: usize, failed: bool) -> Value {
    line_with(
        "user",
        json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": id,
            "is_error": failed, "content": "x".repeat(chars)}]}),
    )
}

fn media_result(id: &str, kind: &str, data_chars: usize) -> Value {
    line_with(
        "user",
        json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": id,
            "content": [{"type": kind, "source": {"type": "base64", "data": "x".repeat(data_chars)}}]}]}),
    )
}

fn prompt(content: Value) -> Value {
    line_with("user", json!({"role": "user", "content": content}))
}

fn line_with(kind: &str, message: Value) -> Value {
    json!({"type": kind, "sessionId": "s1", "timestamp": TS, "cwd": "/work/alpha",
           "message": message})
}

fn compaction(metadata: Value) -> Value {
    json!({"type": "system", "subtype": "compact_boundary", "sessionId": "s1",
           "timestamp": TS, "cwd": "/work/alpha", "compactMetadata": metadata})
}

fn records(lines: &[Value], trace: bool) -> Records {
    let mut collector = Collector::new(Filter::default(), ENTRY_CAP);
    if trace {
        collector = collector.traced();
    }
    collector.add_file(jsonl(lines).as_bytes());
    collector.finish()
}

fn run(lines: &[Value]) -> Breakdown {
    breakdown(&records(lines, true), &Prices::default())
}

fn detail(lines: &[Value]) -> super::Detail {
    run(lines).detail.unwrap()
}

#[test]
fn a_large_read_has_5000_estimated_tokens_and_a_write_and_a_read_cost() {
    let call = [read("a", SECRET_PATH, None)];
    let lines = [
        request("m1", 100, 0, &call),
        result("a", 20_000, false),
        request("m2", 100, 0, &[]),
        request("m3", 100, 0, &[]),
    ];
    let large = detail(&lines).large_reads;
    assert_eq!((large.count, large.tokens), (1, 5_000));
    // One write at m2 and one read at m3.
    assert!(
        close(large.cost_usd, 5_000.0 * (3.75 + 0.30) / 1e6),
        "{large:?}"
    );
    let small = [call, [read("a", SECRET_PATH, None)]].concat();
    let lines = [
        request("m1", 100, 0, &small[..1]),
        result("a", 19_996, false),
    ];
    assert_eq!(detail(&lines).large_reads.count, 0);
}

#[test]
fn a_repeated_read_needs_the_same_file_and_range() {
    let lines = [
        request("m1", 100, 0, &[read("a", SECRET_PATH, None)]),
        result("a", 400, false),
        request(
            "m2",
            100,
            0,
            &[
                read("b", SECRET_PATH, None),
                read("c", SECRET_PATH, Some(5)),
            ],
        ),
        result("b", 400, false),
        result("c", 400, false),
        request("m3", 100, 0, &[read("d", "/work/other.rs", None)]),
        result("d", 400, false),
        request("m4", 100, 0, &[]),
    ];
    let repeated = detail(&lines).repeated_reads;
    // Only "b" repeats: "c" has another range, "d" another file.
    assert_eq!((repeated.count, repeated.tokens), (1, 100));
}

#[test]
fn an_edit_of_the_file_ends_the_repeat() {
    let edit = ("e", "Edit", json!({"file_path": SECRET_PATH}));
    let lines = [
        request("m1", 100, 0, &[read("a", SECRET_PATH, None)]),
        result("a", 400, false),
        request("m2", 100, 0, &[edit]),
        result("e", 10, false),
        request("m3", 100, 0, &[read("b", SECRET_PATH, None)]),
        result("b", 400, false),
        request("m4", 100, 0, &[read("c", SECRET_PATH, None)]),
        result("c", 400, false),
        request("m5", 100, 0, &[]),
    ];
    // "b" follows the edit, so it is new. "c" repeats "b".
    assert_eq!(detail(&lines).repeated_reads.count, 1);
}

#[test]
fn a_compaction_ends_the_repeat_and_the_cache_reads() {
    let call = [read("a", SECRET_PATH, None)];
    let lines = [
        request("m1", 100, 0, &call),
        result("a", 20_000, false),
        request("m2", 100, 0, &[read("b", SECRET_PATH, None)]),
        compaction(json!({"preTokens": 1000, "postTokens": 100})),
        result("b", 400, false),
        request("m3", 100, 0, &[]),
        request("m4", 100, 0, &[]),
    ];
    let detail = detail(&lines);
    assert_eq!(detail.repeated_reads.count, 0);
    // The large read has a write at m2 only: the compaction comes before m3.
    assert!(close(detail.large_reads.cost_usd, 5_000.0 * 3.75 / 1e6));
    assert_eq!(detail.compaction.count, 1);
    assert_eq!(
        (
            detail.compaction.tokens_before,
            detail.compaction.tokens_after
        ),
        (1000, 100)
    );
}

#[test]
fn a_compaction_without_token_counts_is_counted_but_not_summed() {
    let lines = [
        compaction(json!({"preTokens": 500, "postTokens": 50})),
        compaction(json!({"trigger": "manual"})),
    ];
    let compaction = detail(&lines).compaction;
    assert_eq!((compaction.count, compaction.measured), (2, 1));
    assert_eq!(compaction.tokens_before, 500);
}

#[test]
fn a_failure_loop_needs_three_failed_results_in_a_row() {
    let two = [
        request(
            "m1",
            1000,
            0,
            &[read("a", "/x", None), read("b", "/y", None)],
        ),
        result("a", 5, true),
        result("b", 5, true),
        request("m2", 1000, 100, &[]),
    ];
    assert_eq!(detail(&two).failure_loop.requests, 0);
    let three = [
        request(
            "m1",
            1000,
            0,
            &[
                read("a", "/x", None),
                read("b", "/y", None),
                read("c", "/z", None),
            ],
        ),
        result("a", 5, true),
        result("b", 5, true),
        result("c", 5, true),
        request("m2", 1000, 100, &[]),
    ];
    let loop_row = detail(&three).failure_loop;
    assert_eq!(loop_row.requests, 1);
    // m2: 1000 input tokens at 3 and 100 output tokens at 15.
    assert!(close(loop_row.cost_usd, 0.0045), "{loop_row:?}");
}

#[test]
fn a_good_result_ends_a_failure_loop() {
    let list = [read("a", "/x", None), read("b", "/y", None)];
    let lines = [
        request("m1", 100, 0, &list),
        result("a", 5, true),
        result("b", 5, true),
        request("m2", 100, 0, &[read("c", "/z", None)]),
        result("c", 5, true),
        request("m3", 100, 0, &[]),
        prompt(json!("go on")),
        request("m4", 100, 0, &[read("d", "/w", None)]),
        result("d", 5, false),
        request("m5", 100, 0, &[]),
    ];
    // The third failure comes before m3, so m3 counts. A prompt does not end the streak, as in
    // the report, so m4 counts. The good result "d" ends it: m5 does not count.
    assert_eq!(detail(&lines).failure_loop.requests, 2);
}

#[test]
fn an_image_result_and_a_document_prompt_count_with_their_blocks() {
    let image = [read("a", "/img.png", None)];
    let document = json!([
        {"type": "text", "text": "see"},
        {"type": "document", "source": {"type": "base64", "data": "x".repeat(400)}}
    ]);
    let lines = [
        request("m1", 100, 0, &image),
        media_result("a", "image", 8_000),
        request("m2", 100, 0, &[]),
        prompt(document),
        request("m3", 100, 0, &[]),
    ];
    let media = detail(&lines).images_and_documents;
    // An image costs at most 1,600 tokens. The document has 400 characters: 100 tokens.
    assert_eq!((media.images, media.documents, media.tokens), (1, 1, 1_700));
    // The image: write at m2 and one read at m3. The document: write at m3.
    let want = 1_600.0 * (3.75 + 0.30) / 1e6 + 100.0 * 3.75 / 1e6;
    assert!(close(media.cost_usd, want), "{media:?}");
}

#[test]
fn turns_go_to_a_bucket_by_their_requests() {
    let lines = [
        prompt(json!("first")),
        request("m1", 1000, 0, &[]),
        request("m2", 1000, 0, &[]),
        prompt(json!("second")),
        request("m3", 1000, 0, &[]),
        prompt(json!("third, with no request")),
    ];
    let turns = detail(&lines).turns;
    assert_eq!(
        (turns[0].length, turns[0].turns, turns[0].requests),
        ("1 request", 1, 1)
    );
    assert_eq!((turns[1].turns, turns[1].requests), (1, 2));
    assert!(close(turns[1].cost_usd, 0.006));
    assert_eq!(turns[2].turns, 0);
}

#[test]
fn the_summary_after_a_compaction_is_no_turn() {
    let mut summary = prompt(json!("This session is continued ..."));
    summary["isCompactSummary"] = json!(true);
    let lines = [summary, request("m1", 1000, 0, &[])];
    assert!(detail(&lines).turns.iter().all(|t| t.turns == 0));
}

#[test]
fn the_estimate_is_checked_against_the_growth_of_the_prompt() {
    let call = [read("a", "/x", None)];
    let lines = [
        request("m1", 1000, 50, &call),
        result("a", 4_000, false),
        request("m2", 2050, 0, &[]),
    ];
    // Growth 1050 tokens. Estimate: the 50 output tokens and 1000 result tokens.
    let check = detail(&lines).estimate_check.unwrap();
    assert_eq!(check.pairs, 1);
    assert!((check.ratio - 1.0).abs() < 1e-9, "{check:?}");
    assert!(to_text(&run(&lines)).contains("checked: estimate / measured"));
}

#[test]
fn with_no_pair_of_requests_the_estimate_is_not_checked() {
    let lines = [request("m1", 1000, 0, &[])];
    let breakdown = run(&lines);
    assert!(breakdown.detail.as_ref().unwrap().estimate_check.is_none());
    assert!(to_text(&breakdown).contains("not checked"));
    // A prompt between two requests breaks the pair: its text is not measured.
    let lines = [
        request("m1", 1000, 0, &[]),
        prompt(json!("more")),
        request("m2", 2000, 0, &[]),
    ];
    assert!(detail(&lines).estimate_check.is_none());
}

#[test]
fn another_agent_gives_no_detail() {
    let mut collector = Collector::new(Filter::default(), ENTRY_CAP).format(LogFormat::Codex);
    collector.add_file(&b""[..]);
    let breakdown = breakdown(&collector.finish(), &Prices::default());
    assert!(breakdown.detail.is_none());
    assert_eq!(breakdown.failure_loops, None);
    let text = to_text(&breakdown);
    assert!(text.contains("failure loops: not available"), "{text}");
    assert!(text.contains("compaction: not available"), "{text}");
    // Claude Code logs without a trace run also have no detail.
    let plain = records(&[request("m1", 1, 0, &[])], false);
    assert!(
        super::breakdown(&plain, &Prices::default())
            .detail
            .is_none()
    );
}

#[test]
fn the_output_has_no_path_hash_or_content() {
    let lines = [
        request("m1", 100, 0, &[read("a", SECRET_PATH, None)]),
        result("a", 20_000, false),
        request("m2", 100, 0, &[]),
    ];
    let result = run(&lines);
    let json = to_json(&result).unwrap();
    for text in [json, to_text(&result), format!("{result:?}")] {
        assert!(!text.contains("SECRET-PATH"), "{text}");
        assert!(!text.contains("file_path"), "{text}");
    }
}

#[test]
fn a_trace_run_does_not_change_the_report() {
    let call = [read("a", SECRET_PATH, None)];
    let lines = [
        prompt(json!("hello")),
        request("m1", 100, 0, &call),
        result("a", 400, true),
        compaction(json!({"preTokens": 9, "postTokens": 1})),
        request("m2", 100, 5, &[]),
    ];
    let prices = Prices::default();
    let plain = summary_json(&summarize(&records(&lines, false), &prices)).unwrap();
    let traced = summary_json(&summarize(&records(&lines, true), &prices)).unwrap();
    assert_eq!(plain, traced);
}

#[test]
fn a_full_trace_drops_events_and_says_so() {
    let mut collector = Collector::new(Filter::default(), 3).traced();
    let lines: Vec<Value> = (0..5)
        .map(|n| request(&format!("m{n}"), 1, 0, &[]))
        .collect();
    collector.add_file(jsonl(&lines).as_bytes());
    let records = collector.finish();
    assert!(records.cap_reached);
    assert!(breakdown(&records, &Prices::default()).entry_cap_reached);
}
