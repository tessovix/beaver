#![allow(clippy::unwrap_used, reason = "test code")]
//! The tool `beaver-stats`. All data here is invented.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Source, call_of, stats};
use crate::meter::time::format_utc;
use crate::price::Prices;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-stats-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const FAKE_PATH: &str = "/w/SECRET-PATH-MARKER";
const FAKE_SESSION: &str = "SESSION-5d1e-FAKE";

/// A log with two requests of today, with a fake path and a fake session id.
fn source(tmp: &TempDir) -> Source {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let time = format_utc(now);
    let line = |id: &str| {
        json!({"type": "assistant", "sessionId": FAKE_SESSION, "requestId": id,
            "timestamp": time, "cwd": FAKE_PATH,
            "message": {"id": id, "model": "claude-sonnet-4",
                "content": [{"type": "tool_use", "id": "t", "name": "Read",
                    "input": {"file_path": FAKE_PATH}}],
                "usage": {"input_tokens": 1000, "output_tokens": 10}}})
        .to_string()
    };
    let dir = tmp.0.join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("s.jsonl"), [line("a"), line("b")].join("\n")).unwrap();
    Source::new(vec![dir], Prices::default())
}

#[test]
fn a_valid_call_gives_the_numbers_and_no_path_or_session_id() {
    let tmp = TempDir::new();
    // No delegation records: delegation is off.
    let text = stats(&source(&tmp), &tmp.0.join("delegations.jsonl"), 7, None).unwrap();
    let got: Value = serde_json::from_str(&text).unwrap();
    for key in [
        "days",
        "totals",
        "cache_hit_share",
        "token_types",
        "models",
        "tools",
    ] {
        assert!(got.get(key).is_some(), "{key}: {text}");
    }
    assert_eq!(got["days"], 7);
    assert_eq!(got["totals"]["requests"], 2);
    assert_eq!(got["models"][0]["model"], "claude-sonnet-4");
    assert_eq!(got["delegation_all_time"]["calls"], 0);
    for secret in [FAKE_PATH, FAKE_SESSION, "SECRET-PATH", "SESSION-5d1e"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    assert!(text.len() < 6 * 1024);
}

#[test]
fn a_read_error_gives_a_text_with_no_path() {
    let tmp = TempDir::new();
    let missing = Source::new(vec![tmp.0.join("SECRET-PATH-MARKER")], Prices::default());
    let error = stats(&missing, &tmp.0.join("delegations.jsonl"), 7, None).unwrap_err();
    assert!(
        !error.contains("SECRET-PATH") && !error.contains("beaver-stats-"),
        "{error}"
    );
}

fn days_of(value: Value) -> Result<u32, String> {
    call_of(value).map(|call| call.days)
}

#[test]
fn the_days_have_a_range_and_a_default() {
    assert_eq!(days_of(json!({})).unwrap(), 30);
    assert_eq!(days_of(json!({"days": 1})).unwrap(), 1);
    assert_eq!(days_of(json!({"days": 90})).unwrap(), 90);
    for bad in [
        json!({"days": 0}),
        json!({"days": 91}),
        json!({"days": -1}),
        json!({"days": "x"}),
        json!({"days": 1.5}),
        json!({"days": 5, "path": "/x"}),
    ] {
        let error = days_of(bad).unwrap_err();
        assert!(
            error.starts_with("the arguments are not correct"),
            "{error}"
        );
    }
}

#[test]
fn a_name_with_a_control_character_or_over_100_chars_is_dropped() {
    let summary = json!({
        "models": [{"model": "good"}, {"model": "bad\nname"}, {"model": "x".repeat(101)}],
        "tools": [{"name": "Read"}, {"name": "a\u{1b}b"}],
        "unused_mcp": {"servers": ["ok", "no\tpe"], "note": "n"},
    });
    let text = super::compose(&summary, 7, &crate::delegate::Summary::default(), None);
    let got: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(got["models"], json!([{"model": "good"}]));
    assert_eq!(got["tools"], json!([{"name": "Read"}]));
    assert_eq!(got["unused_mcp"]["servers"], json!(["ok"]));
}

#[test]
fn the_lists_have_a_cap() {
    let models: Vec<_> = (0..20).map(|n| json!({"model": format!("m{n}")})).collect();
    let tools: Vec<_> = (0..30).map(|n| json!({"name": format!("t{n}")})).collect();
    let summary = json!({"models": models, "tools": tools});
    let text = super::compose(&summary, 7, &crate::delegate::Summary::default(), None);
    let got: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(got["models"].as_array().unwrap().len(), 10);
    assert_eq!(got["tools"].as_array().unwrap().len(), 15);
}

#[test]
fn the_carry_cost_and_the_idle_gaps_are_in_the_output() {
    let tmp = TempDir::new();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let request = |id: &str, seconds: u64, read: u64| {
        json!({"type": "assistant", "sessionId": FAKE_SESSION, "requestId": id,
            "timestamp": format_utc(now + seconds), "cwd": FAKE_PATH,
            "message": {"id": id, "model": "claude-sonnet-4",
                "content": [{"type": "tool_use", "id": "t", "name": "Bash", "input": {}}],
                "usage": {"input_tokens": 0, "cache_read_input_tokens": read,
                    "cache_creation_input_tokens": 100_000 - read}}})
        .to_string()
    };
    let result = json!({"type": "user", "sessionId": FAKE_SESSION,
        "timestamp": format_utc(now + 1), "cwd": FAKE_PATH,
        "message": {"role": "user", "content": [{"type": "tool_result",
            "tool_use_id": "t", "content": "x".repeat(4000)}]}})
    .to_string();
    let lines = [request("a", 0, 0), result, request("b", 600, 1_000)];
    let dir = tmp.0.join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("s.jsonl"), lines.join("\n")).unwrap();
    let source = Source::new(vec![dir], Prices::default());
    let text = stats(&source, &tmp.0.join("delegations.jsonl"), 7, None).unwrap();
    let got: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(got["carry"]["rows"][0]["name"], "Bash");
    assert_eq!(got["idle_gaps"]["bands"][0]["restarts"], 1);
    for secret in [FAKE_PATH, FAKE_SESSION] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    assert!(text.len() < 6 * 1024);
}

fn today() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    format_utc(now)[..10].to_owned()
}

#[test]
fn compare_since_adds_the_compare_block_with_no_path_or_session_id() {
    let tmp = TempDir::new();
    let records = tmp.0.join("delegations.jsonl");
    let without = stats(&source(&tmp), &records, 7, None).unwrap();
    assert!(!without.contains("\"compare\""));
    let text = stats(&source(&tmp), &records, 7, Some(&today())).unwrap();
    let got: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(got["compare"]["verdict"], "not enough data");
    assert_eq!(got["compare"]["since"], today());
    assert!(
        got["compare"]["note"]
            .as_str()
            .unwrap()
            .contains("not a cause")
    );
    for secret in [FAKE_PATH, FAKE_SESSION, "SECRET-PATH", "SESSION-5d1e"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
}

#[test]
fn a_bad_compare_date_gives_a_clear_error() {
    let tmp = TempDir::new();
    let records = tmp.0.join("delegations.jsonl");
    for bad in ["2026-13-45", "yesterday", "2099-01-01", "2001-01-01"] {
        let error = stats(&source(&tmp), &records, 7, Some(bad)).unwrap_err();
        assert!(
            error.starts_with("the arguments are not correct"),
            "{error}"
        );
        assert!(!error.contains("SECRET-PATH"), "{error}");
    }
    let call = call_of(json!({"compare_since": "2026-11-10"})).unwrap();
    assert_eq!(call.compare_since.as_deref(), Some("2026-11-10"));
    assert!(call_of(json!({"compare_since": 5})).is_err());
}

#[test]
fn the_nudges_block_is_in_the_output_with_no_session_id_or_hash() {
    use crate::nudge::{Event, Kind, events_path};
    use crate::paths::load_or_create_salt;
    use crate::profile::salted_hash;

    let tmp = TempDir::new();
    let hash = salted_hash(&load_or_create_salt(&tmp.0).unwrap(), FAKE_SESSION);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let event = Event {
        ts_ms: now_ms,
        kind: Kind::Big,
        session_hash: hash.clone(),
        tokens_bucket: 150_000,
    };
    std::fs::write(
        events_path(&tmp.0),
        format!("{}\n", serde_json::to_string(&event).unwrap()),
    )
    .unwrap();
    let source = source(&tmp).with_nudges(tmp.0.clone());
    let text = stats(&source, &tmp.0.join("delegations.jsonl"), 7, None).unwrap();
    let got: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(got["nudges"]["shown"], 1);
    assert_eq!(got["nudges"]["big"], 1);
    for secret in [FAKE_SESSION, hash.as_str()] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    // With no event, the block is not there.
    let tmp = TempDir::new();
    let source = source_with_nudges_only(&tmp);
    let text = stats(&source, &tmp.0.join("delegations.jsonl"), 7, None).unwrap();
    let got: Value = serde_json::from_str(&text).unwrap();
    assert!(got.get("nudges").is_none());
}

fn source_with_nudges_only(tmp: &TempDir) -> Source {
    source(tmp).with_nudges(tmp.0.clone())
}

#[test]
fn unused_listings_keep_clean_names_and_a_group_cap() {
    let mut groups: Vec<_> = (0..20)
        .map(|n| json!({"name": format!("g{n}"), "largest_unused": ["ok", "b\u{7}ad"]}))
        .collect();
    groups.insert(0, json!({"name": "x".repeat(101), "largest_unused": []}));
    let summary = json!({"unused_listings": {"groups": groups, "unused_tokens": 9, "note": "n"}});
    let text = super::compose(&summary, 7, &crate::delegate::Summary::default(), None);
    let got: Value = serde_json::from_str(&text).unwrap();
    let kept = got["unused_listings"]["groups"].as_array().unwrap();
    assert_eq!(kept.len(), 15);
    assert_eq!(kept[0]["name"], "g0");
    assert_eq!(kept[0]["largest_unused"], json!(["ok"]));
    assert_eq!(got["unused_listings"]["unused_tokens"], 9);
}

#[test]
fn bash_programs_keep_clean_names_and_a_row_cap() {
    let mut rows: Vec<_> = (0..12).map(|n| json!({"name": format!("p{n}")})).collect();
    rows.insert(0, json!({"name": "b\u{1b}ad"}));
    let summary = json!({"carry": {"rows": [], "bash_programs": {"rows": rows, "note": "n"}}});
    let text = super::compose(&summary, 7, &crate::delegate::Summary::default(), None);
    let got: Value = serde_json::from_str(&text).unwrap();
    let kept = got["carry"]["bash_programs"]["rows"].as_array().unwrap();
    assert_eq!(kept.len(), 9);
    assert_eq!(kept[0]["name"], "p0");
    assert_eq!(got["carry"]["bash_programs"]["note"], "n");
}
