//! The sessions of `compare`: the split in two sides, the model, and the numbers of a session.

use std::collections::BTreeMap;

use super::Share;
use crate::meter::carry::{main_sessions, price_of};
use crate::meter::collect::Records;
use crate::meter::parse::Request;
use crate::meter::summary::cost_by_type;
use crate::price::Prices;

/// Index of the 5 minute and the 1 hour cache write in the token counts.
const WRITE_TYPES: [usize; 2] = [1, 2];
/// Families that the output names. A model with another name is `other`.
const FAMILIES: [&str; 9] = [
    "opus", "sonnet", "haiku", "gpt", "gemini", "deepseek", "glm", "qwen", "kimi",
];
const OTHER_FAMILY: &str = "other";

/// The numbers of one session that the statistics use.
pub(super) struct Row {
    pub(super) usd: f64,
    pub(super) cache_read: f64,
    pub(super) cache_write: f64,
    pub(super) output: f64,
    pub(super) tokens: f64,
}

/// One session that does not straddle.
pub(super) struct Session<'a> {
    pub(super) requests: Vec<&'a Request>,
    pub(super) prompts: u64,
}

impl Session<'_> {
    /// The numbers per prompt. `None` if a request has no price.
    pub(super) fn row(&self, prices: &Prices) -> Option<Row> {
        let mut cost = [0.0; 5];
        let mut tokens = 0.0;
        for request in &self.requests {
            let price = price_of(prices, request)?;
            for (sum, c) in cost.iter_mut().zip(cost_by_type(&price, request.tokens)) {
                *sum += c;
            }
            tokens += request.tokens.total() as f64;
        }
        let prompts = self.prompts as f64;
        Some(Row {
            usd: cost.iter().sum::<f64>() / prompts,
            cache_read: cost[3] / prompts,
            cache_write: WRITE_TYPES.iter().map(|&i| cost[i]).sum::<f64>() / prompts,
            output: cost[4] / prompts,
            tokens: tokens / prompts,
        })
    }
}

/// The sessions of each side, and the count of sessions that straddle.
pub(super) fn split<'a>(records: &'a Records, since_ms: u64) -> ([Vec<Session<'a>>; 2], u64) {
    let mut sides = [Vec::new(), Vec::new()];
    let mut straddling = 0;
    for (id, requests) in main_sessions(records) {
        let (Some(first), Some(last)) = (requests.first(), requests.last()) else {
            continue;
        };
        if first.ts_ms < since_ms && last.ts_ms >= since_ms {
            straddling += 1;
            continue;
        }
        let prompts = records.prompts.get(id).copied().unwrap_or(0);
        let side = usize::from(first.ts_ms >= since_ms);
        sides[side].push(Session { requests, prompts });
    }
    (sides, straddling)
}

/// The model with the most requests in the list. The lower name wins a tie.
pub(super) fn top_model<'a>(requests: impl Iterator<Item = &'a Request>) -> Option<&'a str> {
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for request in requests {
        *counts.entry(&request.model).or_default() += 1;
    }
    let mut best: Option<(&str, u64)> = None;
    for (model, count) in counts {
        if best.is_none_or(|(_, most)| count > most) {
            best = Some((model, count));
        }
    }
    best.map(|(model, _)| model)
}

/// The family name of a model.
pub(super) fn family_of(model: &str) -> &'static str {
    let model = model.to_lowercase();
    FAMILIES
        .into_iter()
        .find(|family| model.contains(family))
        .unwrap_or(OTHER_FAMILY)
}

pub(super) fn model_share(sessions: &[Session]) -> Vec<Share> {
    let mut counts: BTreeMap<&'static str, u64> = BTreeMap::new();
    for request in sessions.iter().flat_map(|s| &s.requests) {
        *counts.entry(family_of(&request.model)).or_default() += 1;
    }
    let total: u64 = counts.values().sum();
    let mut shares: Vec<Share> = counts
        .into_iter()
        .map(|(family, count)| Share {
            family,
            share: count as f64 / total as f64,
        })
        .collect();
    shares.sort_by(|a, b| b.share.total_cmp(&a.share).then(a.family.cmp(b.family)));
    shares
}
