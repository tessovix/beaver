#![allow(clippy::unwrap_used, reason = "test code")]
//! The cold notice follows the cache lifetime of the session. All data here is invented.

use serde_json::json;

use super::decide::{Kind, SessionState, Snapshot, decide};
use super::tail::last_cache_ttl_in;
use super::{Config, DEFAULT_THRESHOLD};
use crate::meter::CacheTtl;
use crate::price::Price;

const MINUTE_MS: u64 = 60_000;
const NOW: u64 = 1_800_000_000_000;

fn config() -> Config {
    Config {
        enabled: true,
        threshold: DEFAULT_THRESHOLD,
    }
}

fn snapshot(age_ms: u64, cache_ttl: CacheTtl) -> Snapshot {
    Snapshot {
        ts_ms: NOW - age_ms,
        prompt_tokens: 120_000,
        price: Some(Price::flat([3.0, 0.3, 3.75, 15.0])),
        cache_ttl,
    }
}

fn line(five: u64, hour: u64) -> String {
    json!({
        "type": "assistant",
        "timestamp": "2027-01-15T08:00:00Z",
        "sessionId": "s",
        "message": {
            "id": format!("m{five}-{hour}"),
            "model": "claude-sonnet-5-5",
            "usage": {
                "input_tokens": 10,
                "cache_read_input_tokens": 1000,
                "cache_creation_input_tokens": five + hour,
                "cache_creation": {
                    "ephemeral_5m_input_tokens": five,
                    "ephemeral_1h_input_tokens": hour
                },
                "output_tokens": 5
            }
        }
    })
    .to_string()
}

#[test]
fn a_one_hour_cache_gives_no_cold_notice_after_30_minutes() {
    let got = decide(
        &snapshot(30 * MINUTE_MS, CacheTtl::OneHour),
        &SessionState::default(),
        &config(),
        NOW,
    );
    assert_ne!(got.map(|n| n.kind), Some(Kind::Cold));
}

#[test]
fn a_one_hour_cache_gives_a_cold_notice_after_61_minutes_at_the_1h_price() {
    let got = decide(
        &snapshot(61 * MINUTE_MS, CacheTtl::OneHour),
        &SessionState::default(),
        &config(),
        NOW,
    )
    .unwrap();
    assert_eq!(got.kind, Kind::Cold);
    // 120 000 * (3.0 * 2 - 0.30) / 1e6 = 0.684
    assert!(got.text.contains("(about $0.68)"), "{}", got.text);
}

#[test]
fn the_ttl_comes_from_the_last_request_that_wrote_cache() {
    let text = [line(0, 500), line(0, 0)].join("\n");
    assert_eq!(last_cache_ttl_in(text.as_bytes(), false), CacheTtl::OneHour);
    let text = [line(0, 500), line(300, 0)].join("\n");
    assert_eq!(
        last_cache_ttl_in(text.as_bytes(), false),
        CacheTtl::FiveMinutes
    );
}

#[test]
fn no_cache_write_gives_the_5_minute_default() {
    let text = line(0, 0);
    assert_eq!(
        last_cache_ttl_in(text.as_bytes(), false),
        CacheTtl::FiveMinutes
    );
}
