//! The check of the `--since` date and the run of the comparison.

use std::io;

use super::{Compare, of_records};
use crate::meter::collect::Records;
use crate::meter::time::{format_utc, parse_utc_ms};
use crate::price::Prices;

const DAY_MS: u64 = 86_400_000;
/// Length of `YYYY-MM-DD`.
const DATE_CHARS: usize = 10;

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
pub(in crate::meter) fn run(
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
