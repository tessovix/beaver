use axum::http::HeaderValue;

use super::{MAX_ENTRIES, Pauses};
use crate::providers::Candidate;
use crate::serve::rotate::Pause;

const NOW: u64 = 1_000_000;
const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;

fn key(id: &str) -> Candidate {
    Candidate {
        id: id.to_owned(),
        ciphertext: format!("{id}-text"),
        auth: HeaderValue::from_static("x"),
    }
}

fn keys() -> [Candidate; 3] {
    [key("a"), key("b"), key("c")]
}

#[test]
fn the_first_key_with_no_pause_is_next() {
    let keys = keys();
    let mut pauses = Pauses::default();
    assert_eq!(pauses.next(&keys, 0, NOW), Some(0));
    assert_eq!(pauses.next(&keys, 1, NOW), Some(1));
    assert_eq!(pauses.next(&keys, 3, NOW), None);
    assert!(pauses.pause("a", 402, MINUTE, NOW));
    assert!(pauses.pause("b", 429, 2 * MINUTE, NOW));
    assert_eq!(pauses.next(&keys, 0, NOW), Some(2));
    // The first key is back at the end of its pause: no round robin.
    assert_eq!(pauses.next(&keys, 0, NOW + MINUTE), Some(0));
    pauses.pause("c", 429, 3 * MINUTE, NOW);
    assert_eq!(pauses.next(&keys, 0, NOW), None);
    assert_eq!(pauses.first_free(&keys, NOW), Some(NOW + MINUTE));
}

#[test]
fn a_limit_with_no_time_doubles_up_to_10_minutes_until_a_success() {
    let keys = keys();
    let mut pauses = Pauses::default();
    let mut now = NOW;
    for minutes in [1, 2, 4, 8, 10, 10] {
        assert!(pauses.limit("a", None, now));
        let free = pauses.first_free(&keys[..1], now);
        assert_eq!(free, Some(now + minutes * MINUTE));
        now += minutes * MINUTE;
    }
    for _ in 0..100 {
        pauses.limit("a", None, now);
    }
    assert!(pauses.accept("a"));
    pauses.limit("a", None, now);
    assert_eq!(pauses.first_free(&keys[..1], now), Some(now + MINUTE));
}

#[test]
fn the_429_replies_of_one_burst_count_one_time() {
    let keys = keys();
    let mut pauses = Pauses::default();
    for _ in 0..3 {
        pauses.limit("a", None, NOW);
    }
    assert_eq!(pauses.first_free(&keys[..1], NOW), Some(NOW + MINUTE));
    // A reply that comes later in the pause does not count.
    pauses.limit("a", None, NOW + 1);
    let end = NOW + 1 + MINUTE;
    assert_eq!(pauses.first_free(&keys[..1], NOW + 1), Some(end));
    pauses.limit("a", None, end);
    assert_eq!(pauses.first_free(&keys[..1], end), Some(end + 2 * MINUTE));
    // The time of the provider applies also in a pause.
    pauses.limit("a", Some(60 * MINUTE), end);
    assert_eq!(pauses.first_free(&keys[..1], end), Some(end + 60 * MINUTE));
}

#[test]
fn a_first_429_in_a_pause_of_a_different_status_gets_the_first_backoff() {
    let mut pauses = Pauses::default();
    pauses.pause("a", 402, 1000, NOW);
    assert!(pauses.limit("a", None, NOW));
    assert_eq!(pauses.first_free(&keys()[..1], NOW), Some(NOW + MINUTE));
}

#[test]
fn the_time_of_the_provider_replaces_the_backoff_and_counts_as_a_limit() {
    let keys = keys();
    let mut pauses = Pauses::default();
    pauses.limit("a", Some(5000), NOW);
    assert_eq!(pauses.first_free(&keys[..1], NOW), Some(NOW + 5000));
    pauses.limit("a", None, NOW + 5000);
    let free = pauses.first_free(&keys[..1], NOW + 5000);
    assert_eq!(free, Some(NOW + 5000 + 2 * MINUTE));
    // A time of zero starts no pause.
    assert!(!pauses.limit("b", Some(0), NOW));
    assert_eq!(pauses.next(&keys, 1, NOW), Some(1));
}

#[test]
fn a_shorter_pause_does_not_replace_a_longer_one() {
    let mut pauses = Pauses::default();
    assert!(pauses.pause("a", 402, 60 * MINUTE, NOW));
    assert!(!pauses.pause("a", 429, MINUTE, NOW));
    let shown = pauses.shown(NOW);
    let want = Pause {
        until_ms: NOW + 60 * MINUTE,
        status: 402,
    };
    assert_eq!(shown.get("a"), Some(&want));
}

#[test]
fn a_success_ends_a_pause_and_only_then_the_file_changes() {
    let mut pauses = Pauses::default();
    assert!(!pauses.accept("a"));
    pauses.pause("a", 429, MINUTE, NOW);
    assert!(pauses.accept("a"));
    assert!(!pauses.accept("a"));
    assert!(pauses.shown(NOW).is_empty());
}

#[test]
fn an_expired_pause_is_not_shown() {
    let mut pauses = Pauses::default();
    pauses.pause("a", 429, MINUTE, NOW);
    pauses.pause("b", 401, 2 * MINUTE, NOW);
    let shown: Vec<_> = pauses.shown(NOW + MINUTE).into_keys().collect();
    assert_eq!(shown, ["b"]);
}

#[test]
fn a_key_that_is_off_stays_out_until_the_file_has_it() {
    let keys = keys();
    let mut pauses = Pauses::default();
    pauses.turn_off(&keys[0]);
    assert_eq!(pauses.next(&keys, 0, NOW), Some(1));
    // With no write, the key stays out.
    assert_eq!(pauses.next(&keys, 0, NOW + 1000 * DAY), Some(1));
    // A success of an other request does not bring it back.
    pauses.accept("a");
    assert_eq!(pauses.next(&keys, 0, NOW), Some(1));
    // A changed key is a different key.
    let changed = [Candidate {
        ciphertext: "new".to_owned(),
        ..key("a")
    }];
    assert_eq!(pauses.next(&changed, 0, NOW), Some(0));
    // After the write, the new file decides.
    pauses.saved_off("a", NOW);
    assert_eq!(pauses.next(&keys, 0, NOW + 9999), Some(1));
    assert_eq!(pauses.next(&keys, 0, NOW + 10_000), Some(0));
    assert!(pauses.shown(NOW).is_empty());
}

#[test]
fn the_memory_has_a_limit_and_drops_the_oldest_end() {
    let mut pauses = Pauses::default();
    for n in 0..MAX_ENTRIES + 10 {
        let wait = MINUTE + n as u64;
        pauses.pause(&format!("k{n}"), 429, wait, NOW);
    }
    let shown = pauses.shown(NOW);
    assert_eq!(shown.len(), MAX_ENTRIES);
    assert!(!shown.contains_key("k0") && shown.contains_key("k10"));
}
