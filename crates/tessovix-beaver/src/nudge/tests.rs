#![allow(clippy::unwrap_used, reason = "test code")]
//! The pure parts of the hook. All data here is invented.

use serde_json::json;

use super::config::{TOKENS_VAR, config_of};
use super::decide::round_tokens;
use super::input::{checked_transcript, read_input};
use super::store::{
    Event, MAX_EVENT_LINES, MAX_STATE_ENTRIES, States, append_event, read_events, save_states,
};
use super::tail::{TAIL_BYTES, last_in, read_tail};
use super::*;
use crate::meter::CacheTtl;
use crate::meter::time::format_utc;
use crate::price::Price;

const MINUTE_MS: u64 = 60_000;
const NOW: u64 = 1_800_000_000_000;

fn config() -> Config {
    Config {
        enabled: true,
        threshold: DEFAULT_THRESHOLD,
    }
}

/// A reply that is `age_ms` old at `NOW`.
fn snapshot(tokens: u64, age_ms: u64) -> Snapshot {
    Snapshot {
        ts_ms: NOW - age_ms,
        prompt_tokens: tokens,
        price: Some(Price::flat([3.0, 0.3, 3.75, 15.0])),
        cache_ttl: CacheTtl::FiveMinutes,
    }
}

fn state(tokens: u64) -> SessionState {
    SessionState {
        tokens,
        ..SessionState::default()
    }
}

fn kind(notice: Option<Notice>) -> Option<Kind> {
    notice.map(|n| n.kind)
}

#[test]
fn below_the_threshold_gives_no_notice() {
    let got = decide(&snapshot(119_999, 1000), &state(0), &config(), NOW);
    assert_eq!(got, None);
}

#[test]
fn a_big_context_gives_notice_a_with_rounded_tokens() {
    let got = decide(&snapshot(184_000, 1000), &state(0), &config(), NOW).unwrap();
    assert_eq!(got.kind, Kind::Big);
    assert_eq!(
        got.text,
        "Beaver: this chat holds about 180k tokens, and each reply reads all of them again. \
         For a new topic, run /clear. For the same topic, run /compact. To let Claude Code \
         compact on its own at that size, run /autocompact 200k, or set autoCompactWindow to \
         200000 in the Claude Code settings."
    );
}

#[test]
fn notice_a_does_not_repeat_when_the_chat_grows() {
    let seen = state(160_000);
    for tokens in [209_999, 220_000, 270_000, 320_000, 1_000_000] {
        assert_eq!(
            decide(&snapshot(tokens, 1000), &seen, &config(), NOW),
            None,
            "{tokens}"
        );
    }
}

#[test]
fn a_reset_allows_notice_a_again() {
    // The level of the last notice was 400k. 150k is below 50% of it.
    let got = decide(&snapshot(150_000, 1000), &state(400_000), &config(), NOW);
    assert_eq!(kind(got), Some(Kind::Big));
}

#[test]
fn a_reset_without_notice_clears_the_level() {
    let old = state(400_000);
    let small = snapshot(30_000, 1000);
    let next = next_state(&small, &old, None, NOW);
    assert_eq!(next.tokens, 0);
    let regrown = snapshot(150_000, 1000);
    assert_eq!(
        kind(decide(&regrown, &next, &config(), NOW)),
        Some(Kind::Big)
    );
    // After the new notice, a later growth shows nothing.
    let seen = state(150_000);
    assert_eq!(
        decide(&snapshot(320_000, 1000), &seen, &config(), NOW),
        None
    );
    // No reset and no notice: the state stays.
    assert_eq!(next_state(&snapshot(300_000, 1000), &old, None, NOW), old);
}

#[test]
fn a_gap_of_6_minutes_with_120k_gives_notice_b_with_the_cost() {
    let got = decide(&snapshot(120_000, 6 * MINUTE_MS), &state(0), &config(), NOW).unwrap();
    assert_eq!(got.kind, Kind::Cold);
    // 120 000 * (3.75 - 0.30) / 1e6 = 0.414
    assert_eq!(
        got.text,
        "Beaver: you paused 6 minutes, so the cache is cold. This prompt rewrites about 120k \
         tokens (about $0.41). Before a long break or at a usage limit, run /compact while the \
         cache is warm. For a new topic, run /clear."
    );
}

#[test]
fn notice_b_shows_once_for_each_pause() {
    let paused = snapshot(120_000, 6 * MINUTE_MS);
    let first = decide(&paused, &state(0), &config(), NOW).unwrap();
    let after = next_state(&paused, &state(0), Some(&first), NOW);
    assert_eq!(decide(&paused, &after, &config(), NOW + 1000), None);
    // A new reply makes a new pause key.
    let later = Snapshot {
        ts_ms: paused.ts_ms + 20 * MINUTE_MS,
        ..paused
    };
    let got = decide(&later, &after, &config(), NOW + 30 * MINUTE_MS);
    assert_eq!(kind(got), Some(Kind::Cold));
}

#[test]
fn notice_b_wins_over_a_and_never_both() {
    let got = decide(
        &snapshot(200_000, 10 * MINUTE_MS),
        &state(0),
        &config(),
        NOW,
    );
    assert_eq!(kind(got), Some(Kind::Cold));
}

#[test]
fn notice_b_needs_100k_tokens_and_more_than_5_minutes() {
    assert_eq!(
        decide(&snapshot(99_999, 10 * MINUTE_MS), &state(0), &config(), NOW),
        None
    );
    assert_eq!(
        decide(&snapshot(100_000, 5 * MINUTE_MS), &state(0), &config(), NOW),
        None
    );
}

#[test]
fn no_price_row_leaves_out_the_dollar_part() {
    let paused = Snapshot {
        price: None,
        ..snapshot(120_000, 6 * MINUTE_MS)
    };
    let got = decide(&paused, &state(0), &config(), NOW).unwrap();
    assert!(
        got.text
            .contains("rewrites about 120k tokens. Before a long break")
    );
    assert!(!got.text.contains('$'));
}

#[test]
fn a_disabled_config_gives_no_notice() {
    let off = Config {
        enabled: false,
        ..config()
    };
    assert_eq!(decide(&snapshot(500_000, 1000), &state(0), &off, NOW), None);
}

#[test]
fn the_output_is_one_object_with_only_system_message() {
    let notice = Notice {
        kind: Kind::Big,
        text: "Beaver: a \"quoted\" text".to_owned(),
    };
    let value: serde_json::Value = serde_json::from_str(&output(&notice)).unwrap();
    let object = value.as_object().unwrap();
    assert_eq!(object.len(), 1);
    assert_eq!(object["systemMessage"], notice.text);
}

#[test]
fn rounding_goes_to_the_nearest_10k() {
    assert_eq!(round_tokens(184_999), 180_000);
    assert_eq!(round_tokens(185_000), 190_000);
}

fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

#[test]
fn the_variable_wins_over_the_setting() {
    assert!(config_of(true, &env_of(&[])).enabled);
    assert!(!config_of(false, &env_of(&[])).enabled);
    assert!(!config_of(true, &env_of(&[("BEAVER_NUDGE", "0")])).enabled);
    assert!(config_of(false, &env_of(&[("BEAVER_NUDGE", "1")])).enabled);
    // A value that is not 0 or 1 does not count.
    assert!(!config_of(false, &env_of(&[("BEAVER_NUDGE", "maybe")])).enabled);
}

#[test]
fn the_threshold_variable_has_a_range_and_a_default() {
    let threshold =
        |value: &'static [(&'static str, &'static str)]| config_of(true, &env_of(value)).threshold;
    assert_eq!(threshold(&[]), DEFAULT_THRESHOLD);
    assert_eq!(threshold(&[(TOKENS_VAR, "20000")]), 20_000);
    assert_eq!(threshold(&[(TOKENS_VAR, "900000")]), 900_000);
    assert_eq!(threshold(&[(TOKENS_VAR, "19999")]), DEFAULT_THRESHOLD);
    assert_eq!(threshold(&[(TOKENS_VAR, "900001")]), DEFAULT_THRESHOLD);
    assert_eq!(threshold(&[(TOKENS_VAR, "many")]), DEFAULT_THRESHOLD);
}

/// One made-up transcript line. `sidechain` marks a subagent line.
fn line(id: &str, secs: u64, tokens: u64, sidechain: bool) -> String {
    json!({"type": "assistant", "sessionId": "S", "requestId": id,
        "timestamp": format_utc(secs), "isSidechain": sidechain,
        "message": {"id": id, "model": "claude-sonnet-4",
            "usage": {"input_tokens": 10, "cache_read_input_tokens": tokens,
                "cache_creation_input_tokens": 5, "output_tokens": 1}}})
    .to_string()
}

#[test]
fn the_tail_gives_the_last_main_request_and_skips_bad_lines() {
    let text = [
        line("a", 1_700_000_000, 1000, false),
        line("b", 1_700_000_100, 2000, false),
        line("c", 1_700_000_200, 9000, true),
        "{\"type\":\"assistant\",\"messa".to_owned(),
    ]
    .join("\n");
    let got = last_in(text.as_bytes(), false).unwrap();
    assert_eq!(got.prompt_tokens, 2000 + 10 + 5);
    assert_eq!(got.ts_ms, 1_700_000_100_000);
    assert_eq!(got.model, "claude-sonnet-4");
}

#[test]
fn a_large_file_is_read_from_its_end() {
    let dir = std::env::temp_dir().join(format!("beaver-tail-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.jsonl");
    let filler = line("old", 1_700_000_000, 7, false);
    let mut text = String::new();
    while (text.len() as u64) < 2 * TAIL_BYTES {
        text.push_str(&filler);
        text.push('\n');
    }
    text.push_str(&line("new", 1_700_000_500, 4000, false));
    text.push('\n');
    std::fs::write(&file, text).unwrap();
    let got = read_tail(&file)
        .and_then(|tail| tail.last_request())
        .unwrap();
    assert_eq!(got.prompt_tokens, 4015);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_cut_first_line_does_not_count() {
    let full = line("a", 1_700_000_000, 1000, false);
    let part = &full.as_bytes()[10..];
    assert_eq!(last_in(part, true), None);
}

/// A path that is absolute on each system (a path with no drive is not absolute on Windows), as JSON.
fn absolute_path_json() -> String {
    let path = std::env::temp_dir().join("y.jsonl");
    serde_json::to_string(&path.to_string_lossy().to_string()).unwrap()
}

#[test]
fn the_input_ignores_the_prompt_and_checks_the_fields() {
    let path = absolute_path_json();
    let ok = format!(r#"{{"session_id":"abc","transcript_path":{path},"prompt":"p"}}"#);
    let got = read_input(ok.as_bytes()).unwrap();
    assert_eq!(got.session_id, "abc");
    for bad in [
        format!(r#"{{"transcript_path":{path}}}"#),
        format!(r#"{{"session_id":"","transcript_path":{path}}}"#),
        format!(r#"{{"session_id":"a\nb","transcript_path":{path}}}"#),
        r#"{"session_id":"abc","transcript_path":"relative.jsonl"}"#.to_owned(),
        "not json".to_owned(),
        String::new(),
    ] {
        assert_eq!(read_input(bad.as_bytes()), None, "{bad}");
    }
}

#[test]
fn the_input_is_cut_at_1_mib() {
    let path = absolute_path_json();
    let long = format!(
        r#"{{"prompt":"{}","session_id":"abc","transcript_path":{path}}}"#,
        "a".repeat(2 * 1024 * 1024)
    );
    assert_eq!(read_input(long.as_bytes()), None);
}

#[test]
fn a_path_outside_the_roots_a_link_out_and_a_missing_file_fail() {
    let base = std::env::temp_dir().join(format!("beaver-path-{}", uuid::Uuid::new_v4()));
    let root = base.join("projects");
    let outside = base.join("outside");
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let inside_file = root.join("p/t.jsonl");
    let outside_file = outside.join("t.jsonl");
    std::fs::write(&inside_file, "x").unwrap();
    std::fs::write(&outside_file, "x").unwrap();
    let roots = vec![root.clone()];
    assert!(checked_transcript(&inside_file, &roots).is_some());
    assert_eq!(checked_transcript(&outside_file, &roots), None);
    assert_eq!(checked_transcript(&root.join("p/none.jsonl"), &roots), None);
    // A directory is no regular file.
    assert_eq!(checked_transcript(&root.join("p"), &roots), None);
    // A path with `..` that leaves the root.
    assert_eq!(
        checked_transcript(&root.join("p/../../outside/t.jsonl"), &roots),
        None
    );
    #[cfg(unix)]
    {
        let link = root.join("p/link.jsonl");
        std::os::unix::fs::symlink(&outside_file, &link).unwrap();
        assert_eq!(checked_transcript(&link, &roots), None);
    }
    std::fs::remove_dir_all(base).ok();
}

fn event(n: u64) -> Event {
    Event {
        ts_ms: n,
        kind: Kind::Big,
        session_hash: format!("hash{n}"),
        tokens_bucket: 150_000,
    }
}

#[test]
fn the_state_file_keeps_200_entries_and_drops_the_oldest() {
    let dir = std::env::temp_dir().join(format!("beaver-state-{}", uuid::Uuid::new_v4()));
    let file = dir.join("state.json");
    let states: States = (0..250_u64)
        .map(|n| {
            let entry = SessionState {
                updated_ms: n,
                ..SessionState::default()
            };
            (format!("h{n}"), entry)
        })
        .collect();
    save_states(&file, states).unwrap();
    let saved = super::store::load_states(&file);
    assert_eq!(saved.len(), MAX_STATE_ENTRIES);
    assert!(!saved.contains_key("h49"));
    assert!(saved.contains_key("h50"));
    assert!(saved.contains_key("h249"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_events_file_keeps_the_last_5000_lines() {
    let dir = std::env::temp_dir().join(format!("beaver-events-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("nudges.jsonl");
    let old: Vec<String> = (0..MAX_EVENT_LINES as u64)
        .map(|n| serde_json::to_string(&event(n)).unwrap())
        .collect();
    std::fs::write(&file, old.join("\n") + "\n").unwrap();
    append_event(&file, &event(9999)).unwrap();
    let events = read_events(&file);
    assert_eq!(events.len(), MAX_EVENT_LINES);
    assert_eq!(events[0].ts_ms, 1);
    assert_eq!(events[MAX_EVENT_LINES - 1].ts_ms, 9999);
    std::fs::remove_dir_all(dir).ok();
}
