//! The DeepSeek rows and their peak hours (api-docs.deepseek.com/quick_start/pricing, checked
//! on 2026-11-30).

#[cfg(test)]
mod tests;

/// Off-peak prices: input, cache read, cache write, output. The page gives no cache write price,
/// so the row has the input price.
pub(super) const ROWS: [(&str, [f64; 4]); 4] = [
    ("deepseek-flash", [0.15, 0.003, 0.15, 0.60]),
    ("deepseek-v4-flash", [0.15, 0.003, 0.15, 0.60]),
    ("deepseek-v4-flash-vision-exp", [0.15, 0.003, 0.15, 0.60]),
    ("deepseek-v4-pro", [0.66, 0.022, 0.66, 1.98]),
];

/// A peak price is this number of times the off-peak price.
pub(super) const FACTOR: f64 = 2.0;

const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;

/// True from 01:00 to 04:00 and from 06:00 to 10:00 UTC (start included, end excluded), Monday
/// to Friday. The page makes Chinese public holidays off-peak. Beaver does not know these days,
/// so it can show a cost that is too high for them.
pub(super) fn is_peak(ts_ms: u64) -> bool {
    // 1970-01-01 was a Thursday. Day 0 of this count is a Monday.
    let weekday = (ts_ms / DAY_MS + 3) % 7;
    let hour = ts_ms % DAY_MS / HOUR_MS;
    weekday < 5 && ((1..4).contains(&hour) || (6..10).contains(&hour))
}
