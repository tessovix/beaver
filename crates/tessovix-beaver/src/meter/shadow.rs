//! The shadow of the subagent saver: what the subagent requests would cost on the next cheaper
//! model of the same seller. It is a calculation only. It changes no request.

use std::collections::BTreeMap;

use serde::Serialize;

use super::collect::Records;
use super::summary::cost_by_type;
use crate::price::Prices;

/// The family of a model name, and the model that the shadow uses for it. Each target is the
/// newest priced model of the next cheaper family. Haiku has no row: no cheaper model exists.
const SHADOW_TARGETS: [(&str, &str); 2] = [
    ("opus", "claude-sonnet-5-5"),
    ("sonnet", "claude-haiku-5-5"),
];

/// The fixed note of the shadow.
const SHADOW_NOTE: &str = "Shadow only. Nothing was changed. Quality was not measured, and the \
     cache of a new model starts empty, so the real saving can differ.";

/// The hint about the default model of subagents.
const SHADOW_HINT: &str = "Subagents that set no model use the model of the main chat. \
     CLAUDE_CODE_SUBAGENT_MODEL sets their default model (for example sonnet). Beaver does not \
     change your settings.";

/// The least shadow difference in USD for the hint.
const HINT_MIN_USD: f64 = 1.0;
/// The least share of the cost of the period that the shadow difference must have for the hint.
const HINT_MIN_SHARE: f64 = 0.10;

/// One pair of models in the shadow.
#[derive(Debug, Serialize)]
pub(super) struct ShadowRow {
    /// The model of the logged requests.
    pub(super) from: String,
    /// The cheaper model of the calculation.
    pub(super) to: &'static str,
    pub(super) requests: u64,
    /// USD at the list price of `from`.
    pub(super) actual_usd: f64,
    /// USD of the same tokens at the list price of `to`.
    pub(super) shadow_usd: f64,
    /// `actual_usd` minus `shadow_usd`.
    pub(super) difference_usd: f64,
}

/// The shadow of all subagent requests.
#[derive(Debug, Serialize)]
pub(super) struct SubagentShadow {
    pub(super) rows: Vec<ShadowRow>,
    /// Requests of all rows.
    pub(super) requests: u64,
    pub(super) actual_usd: f64,
    pub(super) shadow_usd: f64,
    pub(super) difference_usd: f64,
    /// Subagent requests of a mapped family that have no price or no target price.
    pub(super) skipped_requests: u64,
    pub(super) note: &'static str,
    /// The hint about the subagent model. `None` if the difference is small.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) hint: Option<&'static str>,
}

/// The hint if the difference is at least 1 USD and at least 10% of the cost of the period.
pub(super) fn hint_for(difference_usd: f64, period_cost_usd: f64) -> Option<&'static str> {
    (difference_usd >= HINT_MIN_USD && difference_usd >= period_cost_usd * HINT_MIN_SHARE)
        .then_some(SHADOW_HINT)
}

/// The shadow of the subagent requests. `None` if no subagent request has a cheaper model.
pub(super) fn subagent_shadow(records: &Records, prices: &Prices) -> Option<SubagentShadow> {
    shadow_with(records, prices, &SHADOW_TARGETS)
}

/// The shadow with the given table of families and target models.
fn shadow_with(
    records: &Records,
    prices: &Prices,
    targets: &[(&str, &'static str)],
) -> Option<SubagentShadow> {
    let mut pairs: BTreeMap<(&str, &'static str), (u64, f64, f64)> = BTreeMap::new();
    let mut skipped_requests = 0;
    for request in records.requests().filter(|r| r.subagent) {
        let name = request.model.to_lowercase();
        let Some((_, target)) = targets.iter().find(|(family, _)| name.contains(family)) else {
            continue;
        };
        let price = |model: &str| {
            let found = prices.lookup(model, request.seller)?;
            Some(
                cost_by_type(
                    &found
                        .at_time(request.ts_ms)
                        .for_prompt(request.tokens.prompt()),
                    request.tokens,
                )
                .iter()
                .sum::<f64>(),
            )
        };
        let (Some(actual), Some(shadow)) = (price(&request.model), price(target)) else {
            skipped_requests += 1;
            continue;
        };
        let pair = pairs.entry((&request.model, target)).or_default();
        pair.0 += 1;
        pair.1 += actual;
        pair.2 += shadow;
    }
    if pairs.is_empty() && skipped_requests == 0 {
        return None;
    }
    let rows: Vec<ShadowRow> = pairs
        .into_iter()
        .map(
            |((from, to), (requests, actual_usd, shadow_usd))| ShadowRow {
                from: from.to_owned(),
                to,
                requests,
                actual_usd,
                shadow_usd,
                difference_usd: actual_usd - shadow_usd,
            },
        )
        .collect();
    let actual_usd = rows.iter().map(|r| r.actual_usd).sum();
    let shadow_usd = rows.iter().map(|r| r.shadow_usd).sum();
    Some(SubagentShadow {
        requests: rows.iter().map(|r| r.requests).sum(),
        actual_usd,
        shadow_usd,
        difference_usd: actual_usd - shadow_usd,
        rows,
        skipped_requests,
        note: SHADOW_NOTE,
        hint: None,
    })
}

#[cfg(test)]
mod tests;
