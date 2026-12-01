//! Reads the reply of `GET /v1/models`. The reply is untrusted input. Pure: no I/O.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use serde_json::Value;

use super::Model;

#[cfg(test)]
mod tests;

/// Beaver keeps this number of models of one provider at the most.
pub(super) const MAX_MODELS: usize = 3000;
const MAX_ID_BYTES: usize = 200;
/// A price per token times this is a price for 1 million tokens.
const TOKENS_PER_PRICE: f64 = 1_000_000.0;

/// The names of the input, output, cache read, and cache write prices.
const PER_MILLION: [&str; 4] = ["input", "output", "cache_read", "cache_write"];
const PER_TOKEN: [&str; 4] = [
    "prompt",
    "completion",
    "input_cache_read",
    "input_cache_write",
];

/// The models of a reply. `None` if the reply is not a list with a model.
pub(super) fn parse(body: &[u8]) -> Option<BTreeMap<String, Model>> {
    let reply: Value = serde_json::from_slice(body).ok()?;
    let mut models = BTreeMap::new();
    for entry in reply.get("data")?.as_array()? {
        let id = entry.get("id").and_then(Value::as_str);
        let Some(id) = id.filter(|id| is_id(id)) else {
            continue;
        };
        let full = models.len() >= MAX_MODELS;
        match models.entry(id.to_owned()) {
            Entry::Vacant(slot) if !full => {
                slot.insert(model(entry));
            }
            Entry::Vacant(_) => {}
            // Two entries of one id: keep only what the two say.
            Entry::Occupied(mut slot) => {
                let other = model(entry);
                let first: &mut Model = slot.get_mut();
                let free = first.free && other.free;
                if *first != other {
                    *first = Model {
                        free,
                        ..Model::default()
                    };
                }
            }
        }
    }
    (!models.is_empty()).then_some(models)
}

/// True if `id` is 1 to 200 visible ASCII characters.
pub(crate) fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_BYTES && id.bytes().all(|b| b.is_ascii_graphic())
}

/// A finite price of zero or more, from a number or from the text of a number.
fn amount(value: &Value) -> Option<f64> {
    let number = match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    };
    number.filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

/// True if each list of output modalities of the entry has only `text`.
fn text_only(entry: &Value) -> bool {
    let nested = entry
        .get("architecture")
        .and_then(|a| a.get("output_modalities"));
    [entry.get("output_modalities"), nested]
        .into_iter()
        .flatten()
        .all(|list| {
            list.as_array()
                .is_some_and(|list| !list.is_empty() && list.iter().all(|m| m == "text"))
        })
}

/// A model is free only if no price of it is above zero or unreadable, and the input and output
/// prices are zero or the access tier is `free`. A different access tier, or a minimum plan,
/// also makes it not free. The name never counts.
fn model(entry: &Value) -> Model {
    let mut model = Model::default();
    let tier = entry.get("access_tier");
    let tier_free = tier.is_some_and(|tier| tier == "free");
    let other_tier = tier.is_some() && !tier_free;
    let plan = entry.get("min_plan_usd");
    let needs_plan = plan.is_some_and(|plan| plan.as_f64() != Some(0.0));
    let mut zero_prices = false;
    let mut doubt = other_tier || needs_plan || !text_only(entry);
    if let Some(pricing) = entry.get("pricing") {
        let Some(pricing) = pricing.as_object() else {
            return model;
        };
        let unit = pricing.get("unit");
        doubt |= unit.is_some_and(|unit| unit != "per_1m_tokens");
        doubt |= pricing
            .iter()
            .filter(|(name, _)| !matches!(name.as_str(), "unit" | "currency"))
            .any(|(_, value)| amount(value) != Some(0.0));
        let zero = |name: &str| pricing.get(name).and_then(amount) == Some(0.0);
        zero_prices = (zero("input") || zero("prompt")) && (zero("output") || zero("completion"));
        // The scale of a price must be known: a unit, else the names of a price for one token.
        let per_token = pricing.contains_key("prompt") || pricing.contains_key("completion");
        let scale = match unit.and_then(Value::as_str) {
            Some("per_1m_tokens") => Some((PER_MILLION, 1.0)),
            None if unit.is_none() && per_token => Some((PER_TOKEN, TOKENS_PER_PRICE)),
            _ => None,
        };
        let dollars = pricing.get("currency").is_none_or(|c| c == "USD");
        if let Some((names, factor)) = scale.filter(|_| dollars) {
            let [input, output, cache_read, cache_write] = names.map(|name| {
                let price = pricing.get(name).and_then(amount)? * factor;
                price.is_finite().then_some(price)
            });
            model = Model {
                free: false,
                input,
                output,
                cache_read,
                cache_write,
            };
        }
    }
    model.free = !doubt && (zero_prices || tier_free);
    model
}
