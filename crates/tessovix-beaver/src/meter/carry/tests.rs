//! Carry cost numbers. All data here is invented. Prices of "sonnet" per million tokens: input 3,
//! cache read 0.30, cache write 3.75, output 15 USD.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::of_records;
use crate::meter::render::{to_json, to_text};
use crate::meter::summary::summarize;
use crate::meter::tests::{assistant, collect, tool_result, tool_use};
use crate::price::Prices;

const SONNET: &str = "claude-sonnet-4";

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The time `second` seconds after 10:00:00.
fn time(second: u32) -> Value {
    json!(format!(
        "2026-11-20T10:{:02}:{:02}.000Z",
        second / 60,
        second % 60
    ))
}

/// A main request with `input` new input tokens.
fn request(session: &str, id: &str, model: &str, second: u32, input: u64) -> Value {
    let mut line = assistant(session, id, model, json!({"input_tokens": input}));
    line["timestamp"] = time(second);
    line
}

fn subagent(mut line: Value) -> Value {
    line["isSidechain"] = json!(true);
    line
}

/// A result of the call `id`, with `chars` characters, at second `second`.
fn result(session: &str, id: &str, second: u32, chars: usize) -> Value {
    let mut line = tool_result(session, id, false, json!("x".repeat(chars)));
    line["timestamp"] = time(second);
    line
}

fn prices() -> Prices {
    Prices::default()
}

fn carry(lines: &[Value]) -> Option<super::Carry> {
    of_records(&collect(lines), &prices(), 1.0)
}

/// Four main requests. A Bash result of 10000 tokens comes after the first request.
fn bash_lines() -> Vec<Value> {
    vec![
        request("s", "r0", SONNET, 0, 10_000),
        tool_use("s", "c1", "Bash"),
        result("s", "c1", 5, 40_000),
        request("s", "r1", SONNET, 10, 10_000),
        request("s", "r2", SONNET, 20, 10_000),
        request("s", "r3", SONNET, 30, 10_000),
    ]
}

#[test]
fn one_big_result_gives_the_hand_computed_cost() {
    let c = carry(&bash_lines()).expect("carry");
    // Enters at r1. Remaining: r2 and r3. 10000 * (3.75 + 2 * 0.30) / 1e6 = 0.0435 USD.
    assert_eq!(c.rows.len(), 1);
    let row = &c.rows[0];
    assert_eq!(row.name, "Bash");
    assert_eq!((row.calls, row.result_tokens), (1, 10_000));
    assert!(close(row.carry_cost_usd, 0.0435), "{}", row.carry_cost_usd);
    assert!(close(row.mean_remaining_requests, 2.0));
    assert!(close(row.share, 1.0));
    assert!(close(c.total_usd, 0.0435));
    assert!(close(c.share_of_cost.expect("share"), 0.0435));
    assert_eq!(c.unpriced_results, 0);
}

#[test]
fn a_reset_stops_the_count_and_a_result_at_a_reset_is_skipped() {
    let lines = [
        request("s", "r0", SONNET, 0, 10_000),
        tool_use("s", "c1", "Bash"),
        result("s", "c1", 5, 40_000),
        request("s", "r1", SONNET, 10, 10_000),
        tool_use("s", "c2", "Read"),
        result("s", "c2", 15, 4_000),
        // Reset: 4000 is below 50% of 10000.
        request("s", "r2", SONNET, 20, 4_000),
        request("s", "r3", SONNET, 30, 4_000),
    ];
    let c = carry(&lines).expect("carry");
    // The Bash result enters at r1 and stops before the reset at r2: remaining 0.
    // 10000 * 3.75 / 1e6 = 0.0375 USD. The Read result enters at the reset: skipped.
    assert_eq!(c.rows.len(), 1);
    assert!(close(c.total_usd, 0.0375), "{}", c.total_usd);
    assert!(close(c.rows[0].mean_remaining_requests, 0.0));
}

#[test]
fn an_exact_half_is_no_reset() {
    let mut lines = bash_lines();
    lines[5] = request("s", "r3", SONNET, 30, 5_000);
    // r3 has exactly 50% of r2: no reset, so r3 stays in the count.
    let c = carry(&lines).expect("carry");
    assert!(close(c.rows[0].mean_remaining_requests, 2.0));
}

#[test]
fn subagent_requests_and_results_are_ignored() {
    let mut lines = bash_lines();
    lines.push(subagent(request("s", "x1", SONNET, 11, 10_000)));
    lines.push(subagent(request("s", "x2", SONNET, 12, 1)));
    lines.push(subagent(tool_use("s", "c9", "Bash")));
    lines.push(subagent(result("s", "c9", 13, 400_000)));
    let c = carry(&lines).expect("carry");
    assert_eq!((c.rows[0].calls, c.rows[0].result_tokens), (1, 10_000));
    assert!(close(c.total_usd, 0.0435), "{}", c.total_usd);
}

#[test]
fn names_group_as_built_in_mcp_and_other() {
    let lines = [
        request("s", "r0", SONNET, 0, 1_000),
        tool_use("s", "c1", "mcp__server__tool"),
        result("s", "c1", 1, 4_000),
        tool_use("s", "c2", "mcp__other__tool"),
        result("s", "c2", 2, 4_000),
        tool_use("s", "c3", "Skill"),
        result("s", "c3", 3, 4_000),
        tool_use("s", "c4", "Grep"),
        result("s", "c4", 4, 4_000),
        request("s", "r1", SONNET, 10, 1_000),
    ];
    let c = carry(&lines).expect("carry");
    let names: Vec<(&str, u64)> = c.rows.iter().map(|r| (r.name.as_str(), r.calls)).collect();
    assert_eq!(names, [("mcp tool", 2), ("Grep", 1), ("other", 1)]);
    let json = serde_json::to_string(&c).expect("json");
    assert!(
        !json.contains("server") && !json.contains("Skill"),
        "{json}"
    );
}

#[test]
fn a_result_with_no_priced_request_is_counted_and_adds_nothing() {
    let lines = [
        request("s", "q0", "mystery-1", 0, 1_000),
        tool_use("s", "m1", "Bash"),
        result("s", "m1", 1, 4_000),
        request("s", "q1", "mystery-1", 10, 1_000),
    ];
    assert!(carry(&lines).is_none());
    let mut mixed = bash_lines();
    mixed.extend(lines.iter().cloned().map(|mut l| {
        l["sessionId"] = json!("t");
        l
    }));
    let c = carry(&mixed).expect("carry");
    assert_eq!(c.unpriced_results, 1);
    assert!(close(c.total_usd, 0.0435), "{}", c.total_usd);
}

#[test]
fn a_one_hour_write_changes_the_write_price() {
    let mut lines = bash_lines();
    // The whole session writes 1 hour tokens: the write price is twice the input price, 6 USD.
    lines[0]["message"]["usage"] = json!({"input_tokens": 10_000,
        "cache_creation": {"ephemeral_1h_input_tokens": 1}});
    let c = carry(&lines).expect("carry");
    assert!(
        close(c.total_usd, 10_000.0 * (6.0 + 0.6) / 1e6),
        "{}",
        c.total_usd
    );
}

#[test]
fn empty_input_gives_no_carry() {
    assert!(carry(&[]).is_none());
    let s = summarize(&collect(&[]), &prices());
    assert!(!to_json(&s).expect("json").contains("carry"));
}

#[test]
fn the_output_holds_no_session_id_and_no_path() {
    let lines: Vec<Value> = bash_lines()
        .into_iter()
        .map(|mut l| {
            l["sessionId"] = json!("SESSION-ID-MARKER");
            l
        })
        .collect();
    let s = summarize(&collect(&lines), &prices());
    let json = to_json(&s).expect("json");
    let text = to_text(&s, &TimeZone::UTC);
    assert!(json.contains("\"carry\""));
    assert!(text.contains("carry cost of tool results"));
    for output in [json, text] {
        assert!(!output.contains("SESSION-ID"), "{output}");
        assert!(!output.contains("/work"), "{output}");
    }
}
