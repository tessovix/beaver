//! The costs that the proxy writes in a profile row besides the cost of the request, and the
//! names of the price rows.

use super::{Price, Prices, Seller};
use crate::usage::Usage;

/// A model name starts with one of these after the vendor prefix, to get a list cost.
const LIST_FAMILIES: [&str; 2] = ["claude-", "gpt-"];

/// The costs of one proxied request, in USD.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RowCosts {
    /// The cost at the price that applies.
    pub cost: Option<f64>,
    /// The cost with all prompt tokens at the input price.
    pub uncached: Option<f64>,
    /// The cost at the Claude or GPT list price, if a provider with its own price got the request.
    pub list: Option<f64>,
}

impl Price {
    /// Cost in USD with all prompt tokens at the input price; `None` when no usage was observed.
    pub fn uncached_cost(&self, u: &Usage, ts_ms: u64) -> Option<f64> {
        let prompt = [u.input_tokens, u.cache_read_tokens, u.cache_write_tokens]
            .into_iter()
            .flatten()
            .reduce(u64::saturating_add);
        let flat = Usage {
            input_tokens: prompt,
            cache_read_tokens: None,
            cache_write_tokens: None,
            output_tokens: u.output_tokens,
            error: None,
        };
        // The price tier follows the prompt size, so the same tier applies to both costs.
        let tier = self.at_time(ts_ms).for_prompt(prompt.unwrap_or(0));
        Self {
            long_prompt: None,
            ..tier
        }
        .cost(&flat, ts_ms)
    }
}

impl Prices {
    /// The names of the rows of the table, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }
}

/// The name of the model after the vendor prefix (`vendor/model`), in lower case.
fn bare_name(model: &str) -> String {
    model.rsplit('/').next().unwrap_or(model).to_lowercase()
}

/// The costs of a request. `listed` is the price in the model list of a saved provider. A
/// request with no saved provider has no list cost: its cost already is the list cost.
pub fn row_costs(
    prices: &Prices,
    seller: Option<&'static Seller>,
    listed: Option<Price>,
    model: &str,
    u: &Usage,
    ts_ms: u64,
) -> RowCosts {
    let price = listed.or_else(|| prices.lookup(model, seller));
    let cost = price.and_then(|p| p.cost(u, ts_ms));
    let uncached = price.and_then(|p| p.uncached_cost(u, ts_ms));
    let name = bare_name(model);
    let from_list = LIST_FAMILIES.iter().any(|family| name.starts_with(family));
    let list = match (listed, cost) {
        (Some(_), Some(paid)) if from_list && paid != 0.0 => {
            prices.lookup(&name, None).and_then(|p| p.cost(u, ts_ms))
        }
        _ => None,
    };
    RowCosts {
        cost,
        uncached,
        list,
    }
}
