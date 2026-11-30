//! The peak hours of a seller.

use std::ops::Range;

use crate::meter::time::format_utc;

#[cfg(test)]
mod tests;

const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;

/// The hours in which a seller has higher prices.
#[derive(Debug, PartialEq)]
pub(super) struct PeakHours {
    /// UTC hours: start included, end excluded.
    pub(super) windows: &'static [Range<u64>],
    /// The days that have peak hours. Monday is 0.
    pub(super) days: &'static [u64],
    /// A peak price is this number of times the off-peak price.
    pub(super) factor: f64,
    /// UTC dates (`YYYY-MM-DD`) with no peak hours.
    pub(super) holidays: &'static [&'static str],
}

impl PeakHours {
    /// The factor on each price at the time `ts_ms` (Unix milliseconds).
    pub(super) fn factor_at(&self, ts_ms: u64) -> f64 {
        // 1970-01-01 was a Thursday. Day 0 of this count is a Monday.
        let weekday = (ts_ms / DAY_MS + 3) % 7;
        let hour = ts_ms % DAY_MS / HOUR_MS;
        let in_hours =
            self.days.contains(&weekday) && self.windows.iter().any(|w| w.contains(&hour));
        if in_hours && !self.is_holiday(ts_ms) {
            self.factor
        } else {
            1.0
        }
    }

    fn is_holiday(&self, ts_ms: u64) -> bool {
        let time = format_utc(ts_ms / 1000);
        self.holidays.iter().any(|date| time.starts_with(date))
    }
}
