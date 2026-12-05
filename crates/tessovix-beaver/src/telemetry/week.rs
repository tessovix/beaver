//! The week of the report.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The ISO year and week of the UTC time `unix_seconds`, such as `2026-W49`. A time that is out
/// of range gives `unknown`.
pub(super) fn iso_week(unix_seconds: i64) -> String {
    let Ok(time) = Timestamp::from_second(unix_seconds) else {
        return "unknown".to_owned();
    };
    let week = time.to_zoned(TimeZone::UTC).date().iso_week_date();
    format!("{}-W{:02}", week.year(), week.week())
}
