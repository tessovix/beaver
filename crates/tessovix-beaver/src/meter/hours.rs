//! The requests of each UTC hour, for each model and seller.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::collect::Records;
use super::rows::HourRow;
use super::summary::{Cost, cost_of};
use crate::price::{Prices, Seller};

const HOUR_MS: u64 = 3_600_000;

/// The requests of one model and seller in one hour. The saved hours file has these fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct ModelHour {
    pub(super) model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) seller: Option<String>,
    pub(super) requests: u64,
    /// Requests that have a cost.
    pub(super) priced_requests: u64,
    /// New input, 5 minute write, 1 hour write, cache read, output.
    pub(super) tokens: [u64; 5],
    pub(super) cost_usd: f64,
}

/// The rows of each hour, by the Unix seconds of the start of the hour.
pub(super) type Hours = BTreeMap<u64, Vec<ModelHour>>;

/// The hours of the requests in `records`, with the costs of `prices`.
pub(super) fn of_records(records: &Records, prices: &Prices) -> Hours {
    let mut groups: BTreeMap<(u64, &str, Option<&str>), ModelHour> = BTreeMap::new();
    for request in records.requests() {
        let start = request.ts_ms / HOUR_MS * (HOUR_MS / 1000);
        let seller = request.seller.map(Seller::id);
        let row = groups
            .entry((start, &request.model, seller))
            .or_insert_with(|| ModelHour {
                model: request.model.clone(),
                seller: seller.map(str::to_owned),
                requests: 0,
                priced_requests: 0,
                tokens: [0; 5],
                cost_usd: 0.0,
            });
        row.requests += 1;
        for (sum, n) in row.tokens.iter_mut().zip(request.tokens.0) {
            *sum = sum.saturating_add(n);
        }
        if let Some(cost) = cost_of(prices, request).map(Cost::total) {
            row.priced_requests += 1;
            // An infinite number has no JSON form.
            row.cost_usd = (row.cost_usd + cost).min(f64::MAX);
        }
    }
    let mut hours = Hours::new();
    for ((start, ..), row) in groups {
        hours.entry(start).or_default().push(row);
    }
    hours
}

pub(super) fn requests(rows: &[ModelHour]) -> u64 {
    rows.iter().fold(0, |sum, r| sum.saturating_add(r.requests))
}

/// All tokens of all types.
pub(super) fn tokens(rows: &[ModelHour]) -> u64 {
    let all = rows.iter().flat_map(|r| r.tokens);
    all.fold(0, u64::saturating_add)
}

/// The sum of one hour.
pub(super) fn hour_row(start: u64, rows: &[ModelHour]) -> HourRow {
    let priced = rows.iter().any(|r| r.priced_requests > 0);
    let cost = rows.iter().map(|r| r.cost_usd).sum::<f64>();
    HourRow {
        start,
        requests: requests(rows),
        tokens: tokens(rows),
        cost_usd: priced.then(|| cost.min(f64::MAX)),
    }
}
