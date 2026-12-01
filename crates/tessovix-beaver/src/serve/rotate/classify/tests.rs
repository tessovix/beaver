#![allow(clippy::unwrap_used, reason = "test code")]

use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};

use super::{Verdict, can_start, says_blocked, verdict};

const HOUR_MS: u64 = 3_600_000;
/// "Sun, 06 Nov 1994 08:49:37 GMT".
const DATE_MS: u64 = 784_111_777_000;

fn limit(retry_after: Option<&str>) -> Option<u64> {
    let mut headers = HeaderMap::new();
    if let Some(value) = retry_after {
        headers.insert(header::RETRY_AFTER, HeaderValue::from_str(value).unwrap());
    }
    let now = DATE_MS - 90_000;
    match verdict(StatusCode::TOO_MANY_REQUESTS, &headers, now) {
        Verdict::Limit(wait) => wait,
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_status_has_one_meaning() {
    let of = |status: u16| {
        let status = StatusCode::from_u16(status).unwrap();
        verdict(status, &HeaderMap::new(), 0)
    };
    for status in [200, 201, 204] {
        assert_eq!(of(status), Verdict::Accepted, "{status}");
    }
    assert_eq!(of(401), Verdict::Unauthorized);
    assert_eq!(of(402), Verdict::Payment);
    assert_eq!(of(403), Verdict::Forbidden);
    assert_eq!(of(429), Verdict::Limit(None));
    // A redirect does not show that the provider accepts the key.
    for status in [301, 307, 400, 404, 408, 409, 422, 500, 502, 503, 529] {
        assert_eq!(of(status), Verdict::Final, "{status}");
    }
}

#[test]
fn retry_after_has_seconds_or_a_date_and_a_limit() {
    assert_eq!(limit(None), None);
    assert_eq!(limit(Some("0")), Some(0));
    assert_eq!(limit(Some("7")), Some(7000));
    assert_eq!(limit(Some(" 120 ")), Some(120_000));
    assert_eq!(limit(Some("86400")), Some(24 * HOUR_MS));
    for long in ["86401", "999999999999", "99999999999999999999999999"] {
        assert_eq!(limit(Some(long)), Some(24 * HOUR_MS), "{long}");
    }
    assert_eq!(limit(Some("Sun, 06 Nov 1994 08:49:37 GMT")), Some(90_000));
    assert_eq!(limit(Some("Sun, 06 Nov 1994 08:00:00 GMT")), Some(0));
    assert_eq!(
        limit(Some("Wed, 06 Nov 2030 08:49:37 GMT")),
        Some(24 * HOUR_MS)
    );
    for bad in ["", "soon", "-1", "1.5", "5s"] {
        assert_eq!(limit(Some(bad)), None, "{bad}");
    }
}

#[test]
fn only_a_word_of_a_block_counts() {
    for body in [
        r#"{"error":{"message":"Your account is SUSPENDED."}}"#,
        r#"{"error":{"code":"account_deactivated"}}"#,
        "key revoked",
        "Banned",
    ] {
        assert!(says_blocked(body.as_bytes()), "{body}");
    }
    for body in [
        "",
        "forbidden: this model needs a higher plan",
        "unbanned",
        "suspend",
        "irrevocable",
    ] {
        assert!(!says_blocked(body.as_bytes()), "{body}");
    }
}

#[test]
fn no_new_try_starts_after_45_seconds() {
    assert!(can_start(Duration::ZERO));
    assert!(can_start(Duration::from_secs(45)));
    assert!(!can_start(Duration::from_millis(45_001)));
}
