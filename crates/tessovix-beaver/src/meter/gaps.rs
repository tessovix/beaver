//! Idle gaps: the extra cost of a pause that lets the prompt cache go cold.
//!
//! Definitions:
//! - Only main requests count. Requests of one session are in the order of `startup`.
//! - The gap of a request is its `ts_ms` minus the `ts_ms` of the previous main request.
//! - A reset is a request whose prompt is below 50% of the previous prompt (see `carry`). A
//!   reset is no cold restart.
//! - A cold restart is a request that is not a reset, after a gap of more than 5 minutes, whose
//!   cache read tokens are below 50% of the prompt tokens of the previous request.
//! - Extra cost of a cold restart = write tokens * (write price - read price) / 1e6 USD, with the
//!   prices of the model of that request. The write price is a mix of the 5 minute and the 1
//!   hour price, by the write tokens of that request.
//! - Bands: a gap over 5 minutes up to 1 hour, and a gap over 1 hour.
//! - A restart with no price adds no USD. The output counts it in `unpriced_restarts`.
//!
//! The output holds counts, USD, and fixed text. It holds no session id and no path.

use std::fmt::Write as _;

use serde::Serialize;

use super::carry::{is_reset, main_sessions, price_of, write_price};
use super::collect::Records;
use super::parse::Request;
use super::render::money;
use crate::price::Prices;

const MINUTE_MS: u64 = 60_000;
/// A gap longer than this can make the cache go cold.
const COLD_AFTER_MS: u64 = 5 * MINUTE_MS;
/// A gap longer than this is in the second band.
const LONG_AFTER_MS: u64 = 60 * MINUTE_MS;
const BAND_NAMES: [&str; 2] = ["over 5 minutes up to 1 hour", "over 1 hour"];

/// The fixed note.
const NOTE: &str = "Claude Code may use a cache of 5 minutes or of 1 hour. The log does not say \
     which. A pause of more than 5 minutes can cost a rewrite of the whole context. Beaver \
     cannot change this.";

/// The cold restarts of one band of gaps.
#[derive(Debug, Serialize)]
pub(super) struct GapBand {
    pub(super) band: &'static str,
    pub(super) restarts: u64,
    /// USD of the cache write above the cache read price, for the restarts that have a price.
    pub(super) extra_usd: f64,
    /// `extra_usd` over the total cost of the run. 0 if the total cost is 0.
    pub(super) share_of_cost: f64,
}

/// The idle gaps of one meter run.
#[derive(Debug, Serialize)]
pub(super) struct IdleGaps {
    pub(super) bands: Vec<GapBand>,
    /// Cold restarts that have no price.
    pub(super) unpriced_restarts: u64,
    pub(super) note: &'static str,
}

/// True if `current` is a cold restart after `previous`.
fn is_cold_restart(previous: &Request, current: &Request) -> bool {
    let gap = current.ts_ms - previous.ts_ms;
    let read = current.tokens.0[super::parse::Tokens::CACHE_READ];
    gap > COLD_AFTER_MS
        && read.saturating_mul(2) < previous.tokens.prompt()
        && !is_reset(previous, current)
}

/// The idle gaps of `records`. `None` if no cold restart exists. `total_cost_usd` is the total
/// cost of the run.
pub(super) fn of_records(
    records: &Records,
    prices: &Prices,
    total_cost_usd: f64,
) -> Option<IdleGaps> {
    let mut counts = [0_u64; 2];
    let mut extra = [0.0_f64; 2];
    let mut unpriced = 0;
    for main in main_sessions(records).into_values() {
        for pair in main.windows(2) {
            let (previous, current) = (pair[0], pair[1]);
            if !is_cold_restart(previous, current) {
                continue;
            }
            let band = usize::from(current.ts_ms - previous.ts_ms > LONG_AFTER_MS);
            counts[band] += 1;
            let Some(price) = price_of(prices, current) else {
                unpriced += 1;
                continue;
            };
            let write = (current.tokens.0[1] + current.tokens.0[2]) as f64;
            let mix = super::carry::share_1h(&[current]);
            extra[band] += write * (write_price(&price, mix) - price.cache_read) / 1_000_000.0;
        }
    }
    if counts == [0, 0] {
        return None;
    }
    let bands = (0..2)
        .map(|i| GapBand {
            band: BAND_NAMES[i],
            restarts: counts[i],
            extra_usd: extra[i],
            share_of_cost: if total_cost_usd > 0.0 {
                extra[i] / total_cost_usd
            } else {
                0.0
            },
        })
        .collect();
    Some(IdleGaps {
        bands,
        unpriced_restarts: unpriced,
        note: NOTE,
    })
}

/// The idle gaps block of the text report.
pub(super) fn section(out: &mut String, gaps: Option<&IdleGaps>) {
    let Some(g) = gaps else {
        return;
    };
    let _ = writeln!(out, "\nidle gaps (cold restarts, estimate):");
    for band in &g.bands {
        let _ = writeln!(
            out,
            "gap {}: {} restarts, extra cost {} ({:.1}% of the total cost)",
            band.band,
            band.restarts,
            money(Some(band.extra_usd)),
            100.0 * band.share_of_cost
        );
    }
    let _ = writeln!(out, "restarts without price: {}", g.unpriced_restarts);
    let _ = writeln!(out, "{}", g.note);
}

#[cfg(test)]
mod tests;
