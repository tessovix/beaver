//! The main requests of a session: the order, the resets, and the prices of a request.

use std::collections::BTreeMap;

use crate::meter::collect::Records;
use crate::meter::parse::Request;
use crate::meter::startup::order;
use crate::meter::summary::WRITE_1H_FACTOR;
use crate::price::{Price, Prices};

/// The main requests of each session, in the fixed order. A session with no main request has no
/// entry.
pub(in crate::meter) fn main_sessions(records: &Records) -> BTreeMap<&str, Vec<&Request>> {
    let mut sessions: BTreeMap<&str, Vec<&Request>> = BTreeMap::new();
    for request in records.requests().filter(|r| !r.subagent) {
        sessions.entry(&request.session).or_default().push(request);
    }
    for main in sessions.values_mut() {
        main.sort_by(|a, b| order(a).cmp(&order(b)));
    }
    sessions
}

/// True if `current` is a reset: its prompt is below 50% of the prompt of `previous`.
pub(in crate::meter) fn is_reset(previous: &Request, current: &Request) -> bool {
    current.tokens.prompt().saturating_mul(2) < previous.tokens.prompt()
}

/// The prices of the request. `None` if the model has no price.
pub(in crate::meter) fn price_of(prices: &Prices, request: &Request) -> Option<Price> {
    let price = prices.lookup(&request.model, request.seller)?;
    Some(
        price
            .at_time(request.ts_ms)
            .for_prompt(request.tokens.prompt()),
    )
}

/// The mix of the 5 minute and the 1 hour write price, by `share_1h` (from 0 to 1).
pub(in crate::meter) fn write_price(price: &Price, share_1h: f64) -> f64 {
    price.cache_write * (1.0 - share_1h) + price.input * WRITE_1H_FACTOR * share_1h
}

/// The share of 1 hour write tokens in the write tokens of `requests`.
pub(in crate::meter) fn share_1h(requests: &[&Request]) -> f64 {
    let (five, hour) = requests.iter().fold((0.0, 0.0), |(five, hour), r| {
        (five + r.tokens.0[1] as f64, hour + r.tokens.0[2] as f64)
    });
    if five + hour > 0.0 {
        hour / (five + hour)
    } else {
        0.0
    }
}

/// For each index, the index of the first reset after it, or the length of the list.
pub(super) fn next_resets(requests: &[&Request]) -> Vec<usize> {
    let mut next = vec![requests.len(); requests.len()];
    for i in (0..requests.len().saturating_sub(1)).rev() {
        next[i] = if is_reset(requests[i], requests[i + 1]) {
            i + 1
        } else {
            next[i + 1]
        };
    }
    next
}
