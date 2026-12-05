//! `beaver meter compare`: did a change lower the cost? It shows USD and tokens side by side.
//!
//! Definitions:
//! - The unit is one session. Only main requests count (`subagent == false`). The time of the
//!   first main request of a session decides its side: before `--since` (00:00 UTC of that date)
//!   is "before", from it on is "after". A session with main requests on both sides is excluded
//!   and counted in `straddling_sessions`.
//! - Same model only: the kept model is the model with the most main requests in the "after"
//!   sessions (the lower name on a tie). A session keeps its place only if its most common main
//!   model (the lower name on a tie) is the kept model. The output counts the removed sessions
//!   for each side. Without an "after" session, no model filter applies.
//! - The metric of a session is USD per user prompt: the cost of its main requests over its user
//!   prompts. All requests use the SAME current price table, with no cost from the log, so a
//!   change of price cannot change the result. A session with no user prompt, or with one request
//!   that has no price, is skipped and counted. The model filter comes first, then the prompts,
//!   then the prices.
//! - Each session also gives, for each prompt: USD of cache read, USD of cache write (5 minute
//!   and 1 hour), USD of output, and all tokens (all five types).
//! - The value of a side is the median of its sessions (the mean of the two middle values for an
//!   even count). The change is `median(after) - median(before)`, also in percent of the median
//!   of "before" (none if that median is 0).
//! - The 95% interval of the change in USD is a bootstrap: 2000 resamples with a fixed seed and
//!   a small xorshift generator. The same data gives the same output.
//! - The verdict: `not enough data` if a side has fewer than 15 usable sessions (the numbers stay
//!   and the output marks them as weak); `lower` if the whole interval is below 0; `higher` if
//!   the whole interval is above 0; else `no clear change`.
//! - The confounders of a side: the share of main requests by model family (all sessions of the
//!   side that do not straddle, before the model filter), the median main requests of a usable
//!   session, the median startup tokens of a usable session (see `startup`), the usable
//!   sessions, and the excluded sessions.
//!
//! `--since` must be a real date in the form `YYYY-MM-DD`, not in the future, and not before the
//! date of the first request in the logs. The output holds counts, USD, token numbers, a model
//! name, and fixed text. It holds no session id and no path.

use std::io;

use serde::Serialize;

use super::collect::Records;
use super::startup;
use super::time::{format_utc, parse_utc_ms};
use crate::price::Prices;

mod render;
mod session;
mod stats;

pub use render::{to_json, to_text};
use session::{Row, Session, model_share, split, top_model};

/// A side with fewer usable sessions than this gives no verdict.
const MINIMUM_SESSIONS: u64 = 15;
const DAY_MS: u64 = 86_400_000;
/// Length of `YYYY-MM-DD`.
const DATE_CHARS: usize = 10;
/// The median of the startup tokens is the nearest rank of this percent.
const MEDIAN_PERCENT: usize = 50;

/// The fixed note.
const NOTE: &str = "Beaver shows a difference, not a cause. Other changes in the same period \
     (task type, session length, habits) can explain it.";

/// Why a compare run fails. The text holds no path.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CompareError {
    /// The text is not a real date in the form `YYYY-MM-DD`.
    #[error("the date must be a real date in the form YYYY-MM-DD")]
    BadDate,
    /// The date is after today.
    #[error("the date is in the future")]
    Future,
    /// The date is before the first request in the logs.
    #[error("the date is before the first log date, {0}")]
    BeforeFirstLog(String),
    /// The logs hold no request.
    #[error("the logs hold no request")]
    NoLogs,
    /// A log directory cannot be read.
    #[error("cannot read the log directories ({0})")]
    Read(io::ErrorKind),
}

/// The median of one number for each session, before and after the change.
#[derive(Debug, Serialize)]
struct Metric {
    before: f64,
    after: f64,
    /// `after - before`.
    change: f64,
    /// `change` in percent of `before`. `None` if `before` is 0.
    change_percent: Option<f64>,
}

/// The medians and the change of each number per user prompt.
#[derive(Debug, Serialize)]
struct Change {
    usd_per_prompt: Metric,
    /// The 95% interval of the change of `usd_per_prompt`, from low to high.
    interval_usd: [f64; 2],
    /// The same interval in percent of the median before. `None` if that median is 0.
    interval_percent: Option<[f64; 2]>,
    cache_read_usd_per_prompt: Metric,
    cache_write_usd_per_prompt: Metric,
    output_usd_per_prompt: Metric,
    tokens_per_prompt: Metric,
}

/// The share of the main requests of one model family.
#[derive(Debug, Serialize)]
struct Share {
    family: &'static str,
    share: f64,
}

/// The numbers of one side, with its confounders.
#[derive(Debug, Serialize)]
struct Side {
    /// Sessions with a number in the statistics.
    usable_sessions: u64,
    excluded_other_model: u64,
    excluded_no_prompt: u64,
    excluded_unpriced: u64,
    /// Median main requests of a usable session.
    median_requests: f64,
    /// Median startup tokens of a usable session. `None` if no usable session has them.
    #[serde(skip_serializing_if = "Option::is_none")]
    median_startup_tokens: Option<u64>,
    /// Main requests by model family, before the model filter. The largest share comes first.
    model_share: Vec<Share>,
}

/// The result of one compare run.
#[derive(Debug, Serialize)]
pub struct Compare {
    /// The date of `--since`.
    since: String,
    verdict: &'static str,
    /// True if a side has too few sessions: the numbers are weak.
    weak: bool,
    minimum_sessions: u64,
    /// The model that the run keeps. `None` if no session is after the date.
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    /// Sessions with main requests on both sides of the date.
    straddling_sessions: u64,
    before: Side,
    after: Side,
    /// `None` if a side has no usable session.
    #[serde(skip_serializing_if = "Option::is_none")]
    change: Option<Change>,
    note: &'static str,
}

/// The side numbers, and the rows of its usable sessions.
fn side_of(sessions: &[Session], model: Option<&str>, prices: &Prices) -> (Side, Vec<Row>) {
    let mut side = Side {
        usable_sessions: 0,
        excluded_other_model: 0,
        excluded_no_prompt: 0,
        excluded_unpriced: 0,
        median_requests: 0.0,
        median_startup_tokens: None,
        model_share: model_share(sessions),
    };
    let (mut rows, mut requests, mut startup_tokens) = (Vec::new(), Vec::new(), Vec::new());
    for session in sessions {
        if model.is_some_and(|kept| top_model(session.requests.iter().copied()) != Some(kept)) {
            side.excluded_other_model += 1;
        } else if session.prompts == 0 {
            side.excluded_no_prompt += 1;
        } else if let Some(row) = session.row(prices) {
            side.usable_sessions += 1;
            rows.push(row);
            requests.push(session.requests.len() as f64);
            let first = session.requests.iter().min_by_key(|r| startup::order(r));
            startup_tokens.extend(first.map(|r| r.tokens.prompt()).filter(|&n| n > 0));
        } else {
            side.excluded_unpriced += 1;
        }
    }
    side.median_requests = stats::median(&requests);
    startup_tokens.sort_unstable();
    if !startup_tokens.is_empty() {
        side.median_startup_tokens = Some(startup::nearest_rank(&startup_tokens, MEDIAN_PERCENT));
    }
    (side, rows)
}

fn metric(before: &[Row], after: &[Row], pick: fn(&Row) -> f64) -> Metric {
    let median = |rows: &[Row]| stats::median(&rows.iter().map(pick).collect::<Vec<_>>());
    let (before, after) = (median(before), median(after));
    Metric {
        before,
        after,
        change: after - before,
        change_percent: percent_of(after - before, before),
    }
}

/// `part` in percent of `whole`. `None` if `whole` is 0.
fn percent_of(part: f64, whole: f64) -> Option<f64> {
    (whole != 0.0).then(|| 100.0 * part / whole)
}

fn change_of(before: &[Row], after: &[Row]) -> Change {
    let column = |rows: &[Row]| rows.iter().map(|r| r.usd).collect::<Vec<_>>();
    let (low, high) = stats::bootstrap_interval(&column(before), &column(after));
    let usd = metric(before, after, |r| r.usd);
    Change {
        interval_percent: percent_of(low, usd.before)
            .zip(percent_of(high, usd.before))
            .map(|(l, h)| [l, h]),
        usd_per_prompt: usd,
        interval_usd: [low, high],
        cache_read_usd_per_prompt: metric(before, after, |r| r.cache_read),
        cache_write_usd_per_prompt: metric(before, after, |r| r.cache_write),
        output_usd_per_prompt: metric(before, after, |r| r.output),
        tokens_per_prompt: metric(before, after, |r| r.tokens),
    }
}

fn verdict_of(before: u64, after: u64, change: Option<&Change>) -> &'static str {
    let Some(change) = change.filter(|_| before.min(after) >= MINIMUM_SESSIONS) else {
        return "not enough data";
    };
    let [low, high] = change.interval_usd;
    if high < 0.0 {
        "lower"
    } else if low > 0.0 {
        "higher"
    } else {
        "no clear change"
    }
}

/// Compares the sessions of `records` before and after `since_ms` (Unix milliseconds, 00:00 UTC
/// of the date `since`).
fn of_records(records: &Records, prices: &Prices, since: &str, since_ms: u64) -> Compare {
    let ([before, after], straddling) = split(records, since_ms);
    let model = top_model(after.iter().flat_map(|s| s.requests.iter().copied())).map(str::to_owned);
    let (before_side, before_rows) = side_of(&before, model.as_deref(), prices);
    let (after_side, after_rows) = side_of(&after, model.as_deref(), prices);
    let change = (!before_rows.is_empty() && !after_rows.is_empty())
        .then(|| change_of(&before_rows, &after_rows));
    let verdict = verdict_of(
        before_side.usable_sessions,
        after_side.usable_sessions,
        change.as_ref(),
    );
    Compare {
        since: since.to_owned(),
        verdict,
        weak: verdict == "not enough data",
        minimum_sessions: MINIMUM_SESSIONS,
        model,
        straddling_sessions: straddling,
        before: before_side,
        after: after_side,
        change,
        note: NOTE,
    }
}

/// The start of the day `text` (`YYYY-MM-DD`) in Unix milliseconds.
fn day_start_ms(text: &str) -> Result<u64, CompareError> {
    let shape_ok = text.len() == DATE_CHARS
        && text.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    let ms = shape_ok
        .then(|| parse_utc_ms(&format!("{text}T00:00:00Z")))
        .flatten()
        .ok_or(CompareError::BadDate)?;
    // A day that does not exist (like 02-30) rolls over to the next month: the round trip fails.
    if format_utc(ms / 1000).get(..DATE_CHARS) != Some(text) {
        return Err(CompareError::BadDate);
    }
    Ok(ms)
}

/// Validates `since` and computes the comparison. `now_ms` is the time of the run.
pub(super) fn run(
    records: &Records,
    prices: &Prices,
    since: &str,
    now_ms: u64,
) -> Result<Compare, CompareError> {
    let since_ms = day_start_ms(since)?;
    if since_ms > now_ms {
        return Err(CompareError::Future);
    }
    let first_ms = records
        .requests()
        .map(|r| r.ts_ms)
        .min()
        .ok_or(CompareError::NoLogs)?;
    if since_ms < first_ms / DAY_MS * DAY_MS {
        let date = format_utc(first_ms / 1000);
        return Err(CompareError::BeforeFirstLog(date[..DATE_CHARS].to_owned()));
    }
    Ok(of_records(records, prices, since, since_ms))
}

#[cfg(test)]
mod tests;
