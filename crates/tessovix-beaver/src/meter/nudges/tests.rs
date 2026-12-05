//! Nudge numbers. All data here is invented.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::of_records;
use crate::meter::render::{to_json, to_text};
use crate::meter::summary::summarize;
use crate::meter::tests::{assistant, collect};
use crate::meter::time::parse_utc_ms;
use crate::nudge::{Event, Kind};
use crate::price::Prices;
use crate::profile::salted_hash;

const SALT: &str = "test-salt";
const SONNET: &str = "claude-sonnet-4";

/// The time of `second` after 10:00:00 on the day of the logs, in Unix milliseconds.
fn at(second: u64) -> u64 {
    parse_utc_ms(&format!(
        "2026-11-20T10:{:02}:{:02}.000Z",
        second / 60,
        second % 60
    ))
    .unwrap()
}

/// A request at `second` with a prompt of `tokens`.
fn request(session: &str, id: &str, second: u64, tokens: u64) -> Value {
    let usage = json!({"input_tokens": 0, "cache_read_input_tokens": tokens});
    let mut line = assistant(session, id, SONNET, usage);
    line["timestamp"] = json!(format!(
        "2026-11-20T10:{:02}:{:02}.000Z",
        second / 60,
        second % 60
    ));
    line
}

fn event(session: &str, second: u64, kind: Kind) -> Event {
    Event {
        ts_ms: at(second),
        kind,
        session_hash: salted_hash(SALT, session),
        tokens_bucket: 150_000,
    }
}

/// Session "a" resets after 120 seconds. Session "b" never resets.
fn lines() -> Vec<Value> {
    vec![
        request("a", "a0", 0, 100_000),
        request("a", "a1", 60, 100_000),
        request("a", "a2", 120, 100_000),
        request("a", "a3", 180, 10_000),
        request("a", "a4", 240, 12_000),
        request("a", "a5", 300, 14_000),
        request("a", "a6", 360, 16_000),
        request("b", "b0", 0, 100_000),
        request("b", "b1", 60, 110_000),
        request("b", "b2", 120, 120_000),
        request("b", "b3", 180, 130_000),
    ]
}

#[test]
fn a_reset_in_the_next_3_requests_follows_the_notice() {
    let events = [
        // The reset is the second request after the notice.
        event("a", 90, Kind::Big),
        // The notice comes after the reset. No reset follows.
        event("a", 200, Kind::Cold),
        // The same time in the session that never resets.
        event("b", 90, Kind::Big),
        // A session that is not in the logs.
        event("other", 90, Kind::Big),
    ];
    let got = of_records(&collect(&lines()), &events, SALT).unwrap();
    assert_eq!(got.shown, 4);
    assert_eq!(got.big, 3);
    assert_eq!(got.cold, 1);
    assert_eq!(got.followed_by_reset, 1);
    assert!((got.followed_rate - 0.25).abs() < 1e-9);
}

#[test]
fn a_reset_after_the_window_does_not_count() {
    // The reset (a3) is the 4th request after a notice before the first request: too late.
    let early = Event {
        ts_ms: at(0) - 1,
        ..event("a", 0, Kind::Big)
    };
    let got = of_records(&collect(&lines()), &[early], SALT).unwrap();
    assert_eq!(got.followed_by_reset, 0);
    // The reset is the 3rd request after a notice at second 30.
    let later = Event {
        ts_ms: at(30),
        ..event("a", 0, Kind::Big)
    };
    let got = of_records(&collect(&lines()), &[later], SALT).unwrap();
    assert_eq!(got.followed_by_reset, 1);
}

#[test]
fn no_event_gives_no_block() {
    assert!(of_records(&collect(&lines()), &[], SALT).is_none());
}

#[test]
fn fewer_than_10_notices_say_too_few_and_10_do_not() {
    let few: Vec<Event> = (0..9).map(|_| event("a", 90, Kind::Big)).collect();
    let got = of_records(&collect(&lines()), &few, SALT).unwrap();
    assert_eq!(got.judgement, Some("too few notices to judge"));
    let many: Vec<Event> = (0..10).map(|_| event("a", 90, Kind::Big)).collect();
    let got = of_records(&collect(&lines()), &many, SALT).unwrap();
    assert_eq!(got.judgement, None);
    assert_eq!(got.followed_by_reset, 10);
}

#[test]
fn the_json_and_the_text_have_the_block_and_no_session_id() {
    let records = collect(&lines());
    let mut summary = summarize(&records, &Prices::default());
    let json_without: Value = serde_json::from_str(&to_json(&summary).unwrap()).unwrap();
    assert!(json_without.get("nudges").is_none());
    summary.nudges = of_records(&records, &[event("a", 90, Kind::Cold)], SALT);
    let got: Value = serde_json::from_str(&to_json(&summary).unwrap()).unwrap();
    assert_eq!(got["nudges"]["shown"], 1);
    assert_eq!(got["nudges"]["cold"], 1);
    assert_eq!(got["nudges"]["followed_by_reset"], 1);
    assert_eq!(got["nudges"]["judgement"], "too few notices to judge");
    let text = to_text(&summary, &TimeZone::UTC);
    assert!(text.contains("context notices:"), "{text}");
    assert!(text.contains("followed by a reset in the next 3 requests: 1 of 1 (100.0%)"));
    assert!(text.contains("too few notices to judge"));
    assert!(text.contains("shows a link, not a cause"));
}
