//! What the reply of a provider means for the key that got it. Pure: the caller gives the time.

use std::time::Duration;

use axum::http::{HeaderMap, StatusCode, header};
use jiff::fmt::rfc2822::DateTimeParser;

#[cfg(test)]
mod tests;

/// Beaver starts no new try after this time from the start of the request.
const LAST_START: Duration = Duration::from_secs(45);
/// The longest pause that a provider can set.
const MAX_RETRY_AFTER_MS: u64 = 24 * 3_600_000;
/// The words of a provider that blocked a key or an account.
const BLOCK_WORDS: [&[u8]; 4] = [b"suspended", b"banned", b"revoked", b"deactivated"];

/// The meaning of a reply.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// A success: the provider accepts the key.
    Accepted,
    /// 429, with the wait of `Retry-After` in milliseconds.
    Limit(Option<u64>),
    /// 402.
    Payment,
    /// 401.
    Unauthorized,
    /// 403: the body shows if the provider blocked the key.
    Forbidden,
    /// Each other status. The client gets the reply, and no second try starts.
    Final,
}

/// The meaning of a reply with this status and these headers.
pub(super) fn verdict(status: StatusCode, headers: &HeaderMap, now_ms: u64) -> Verdict {
    match status {
        StatusCode::UNAUTHORIZED => Verdict::Unauthorized,
        StatusCode::PAYMENT_REQUIRED => Verdict::Payment,
        StatusCode::FORBIDDEN => Verdict::Forbidden,
        StatusCode::TOO_MANY_REQUESTS => {
            let value = headers.get(header::RETRY_AFTER);
            let text = value.and_then(|value| value.to_str().ok());
            Verdict::Limit(text.and_then(|text| retry_after_ms(text, now_ms)))
        }
        status if status.is_success() => Verdict::Accepted,
        _ => Verdict::Final,
    }
}

/// The wait of a `Retry-After` value: seconds, or an HTTP date. `None` for a different text.
fn retry_after_ms(text: &str, now_ms: u64) -> Option<u64> {
    let text = text.trim();
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        // Only a number that is too large cannot be read.
        let seconds = text.parse::<u64>().unwrap_or(u64::MAX);
        return Some(seconds.saturating_mul(1000).min(MAX_RETRY_AFTER_MS));
    }
    let date = DateTimeParser::new().parse_timestamp(text).ok()?;
    let until = u64::try_from(date.as_millisecond()).unwrap_or_default();
    Some(until.saturating_sub(now_ms).min(MAX_RETRY_AFTER_MS))
}

/// True if `body` has a word of a block, in any case. An underscore ends a word, so
/// `account_deactivated` counts.
pub(super) fn says_blocked(body: &[u8]) -> bool {
    body.split(|b| !b.is_ascii_alphabetic())
        .any(|word| BLOCK_WORDS.iter().any(|b| word.eq_ignore_ascii_case(b)))
}

/// True if a new try can start `elapsed` after the start of the request.
pub(super) fn can_start(elapsed: Duration) -> bool {
    elapsed <= LAST_START
}
