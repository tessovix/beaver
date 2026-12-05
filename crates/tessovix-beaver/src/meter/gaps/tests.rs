//! Idle gap numbers. All data here is invented. Prices of "sonnet" per million tokens: input 3,
//! cache read 0.30, cache write 3.75, output 15 USD.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::of_records;
use crate::meter::render::{to_json, to_text};
use crate::meter::summary::summarize;
use crate::meter::tests::{assistant, collect};
use crate::price::Prices;

const SONNET: &str = "claude-sonnet-4";
const MINUTE: u32 = 60;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A request at `second` after 10:00:00 with read and write tokens (5 minute write).
fn request(session: &str, id: &str, model: &str, second: u32, read: u64, write: u64) -> Value {
    let usage = json!({"input_tokens": 0, "cache_read_input_tokens": read,
        "cache_creation_input_tokens": write});
    let mut line = assistant(session, id, model, usage);
    let (hour, minute, second) = (10 + second / 3600, second / 60 % 60, second % 60);
    line["timestamp"] = json!(format!("2026-11-20T{hour:02}:{minute:02}:{second:02}.000Z"));
    line
}

fn gaps(lines: &[Value], total: f64) -> Option<super::IdleGaps> {
    of_records(&collect(lines), &Prices::default(), total)
}

/// Prompt of 100000 tokens, then every case below.
fn lines() -> Vec<Value> {
    let mut t = 0;
    let mut next = |gap: u32| {
        t += gap;
        t
    };
    vec![
        request("s", "r0", SONNET, next(0), 0, 100_000),
        // Gap of exactly 5 minutes: no cold restart.
        request("s", "r1", SONNET, next(5 * MINUTE), 0, 100_000),
        // 6 minutes, read 10000 < 50000: band 1. Extra 90000 * 3.45 / 1e6.
        request("s", "r2", SONNET, next(6 * MINUTE), 10_000, 90_000),
        // 2 hours, read 20000 < 50000: band 2. Extra 80000 * 3.45 / 1e6.
        request("s", "r3", SONNET, next(7200), 20_000, 80_000),
        // 10 minutes, prompt 3000 < 50% of 100000: a reset, no cold restart.
        request("s", "r4", SONNET, next(10 * MINUTE), 1_000, 2_000),
        // 10 minutes, read 3000 is 100% of the previous prompt 3000: warm.
        request("s", "r5", SONNET, next(10 * MINUTE), 3_000, 0),
    ]
}

#[test]
fn bands_and_the_fifty_percent_rule_match_the_hand_computation() {
    let g = gaps(&lines(), 1.0).expect("gaps");
    assert_eq!(g.bands[0].restarts, 1);
    assert!(close(g.bands[0].extra_usd, 90_000.0 * 3.45 / 1e6), "{g:?}");
    assert_eq!(g.bands[1].restarts, 1);
    assert!(close(g.bands[1].extra_usd, 80_000.0 * 3.45 / 1e6), "{g:?}");
    assert!(close(g.bands[1].share_of_cost, g.bands[1].extra_usd));
    assert_eq!(g.unpriced_restarts, 0);
}

#[test]
fn a_gap_of_exactly_one_hour_is_in_the_first_band() {
    let lines = [
        request("s", "r0", SONNET, 0, 0, 100_000),
        request("s", "r1", SONNET, 3600, 0, 100_000),
    ];
    let g = gaps(&lines, 1.0).expect("gaps");
    assert_eq!((g.bands[0].restarts, g.bands[1].restarts), (1, 0));
}

#[test]
fn a_reset_is_no_cold_restart() {
    let lines = [
        request("s", "r0", SONNET, 0, 0, 100_000),
        request("s", "r1", SONNET, 600, 0, 40_000),
    ];
    assert!(gaps(&lines, 1.0).is_none());
}

#[test]
fn subagent_requests_are_ignored() {
    let mut late = request("s", "x", SONNET, 3 * 3600, 0, 100_000);
    late["isSidechain"] = json!(true);
    let lines = [request("s", "r0", SONNET, 0, 0, 100_000), late];
    assert!(gaps(&lines, 1.0).is_none());
}

#[test]
fn an_unpriced_restart_is_counted_and_adds_no_usd() {
    let lines = [
        request("s", "r0", "mystery-1", 0, 0, 100_000),
        request("s", "r1", "mystery-1", 600, 0, 100_000),
    ];
    let g = gaps(&lines, 0.0).expect("gaps");
    assert_eq!((g.bands[0].restarts, g.unpriced_restarts), (1, 1));
    assert!(close(g.bands[0].extra_usd, 0.0));
    assert!(close(g.bands[0].share_of_cost, 0.0));
}

#[test]
fn empty_input_gives_no_gaps() {
    assert!(gaps(&[], 0.0).is_none());
    let s = summarize(&collect(&[]), &Prices::default());
    assert!(!to_json(&s).expect("json").contains("idle_gaps"));
}

#[test]
fn the_output_holds_no_session_id_and_no_path() {
    let lines: Vec<Value> = lines()
        .into_iter()
        .map(|mut l| {
            l["sessionId"] = json!("SESSION-ID-MARKER");
            l
        })
        .collect();
    let s = summarize(&collect(&lines), &Prices::default());
    let json = to_json(&s).expect("json");
    let text = to_text(&s, &TimeZone::UTC);
    assert!(json.contains("\"idle_gaps\""));
    assert!(text.contains("idle gaps"));
    for output in [json, text] {
        assert!(!output.contains("SESSION-ID"), "{output}");
        assert!(!output.contains("/work"), "{output}");
    }
}
