//! UTC timestamps of the session logs.

/// Length of `YYYY-MM-DDTHH:MM:SS`.
const SECONDS_END: usize = 19;

/// Unix milliseconds of an RFC 3339 UTC time (`Z` or `+00:00`). `None` for all other text.
pub(super) fn parse_utc_ms(text: &str) -> Option<u64> {
    let head = text.get(..SECONDS_END)?.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if separators.iter().any(|&(i, c)| head[i] != c) {
        return None;
    }
    let number = |from: usize, to: usize| {
        head[from..to].iter().try_fold(0u64, |n, b| {
            b.is_ascii_digit().then(|| n * 10 + u64::from(b - b'0'))
        })
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let date_ok = year >= 1970 && (1..=12).contains(&month) && (1..=31).contains(&day);
    if !date_ok || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let millis = fraction_ms(text.get(SECONDS_END..)?)?;
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    Some(seconds * 1000 + millis)
}

/// Milliseconds of the text after the seconds: an optional fraction, then the UTC mark.
fn fraction_ms(tail: &str) -> Option<u64> {
    let body = tail
        .strip_suffix('Z')
        .or_else(|| tail.strip_suffix("+00:00"))?;
    if body.is_empty() {
        return Some(0);
    }
    let digits = body.strip_prefix('.')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let padded = digits.bytes().chain(std::iter::repeat(b'0'));
    Some(padded.take(3).fold(0, |n, b| n * 10 + u64::from(b - b'0')))
}

/// Days since 1970-01-01 (Howard Hinnant's days_from_civil), for years from 1970.
fn days_from_civil(year: u64, month: u64, day: u64) -> u64 {
    let year = year - u64::from(month <= 2);
    let era = year / 400;
    let yoe = year % 400;
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * shifted + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
