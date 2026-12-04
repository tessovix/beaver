//! The table of script classes: tokens for each character, and the cost above the English rate.

use super::{ByScript, ProfileRow, ScriptRow};
use crate::price::Prices;
use crate::profile::Script;

/// Sums of one class.
#[derive(Default)]
struct Sum {
    requests: u64,
    chars: u64,
    tokens: u64,
    /// Tokens of the requests that have an input price.
    priced_tokens: u64,
    /// USD of the priced tokens at the input price.
    priced_usd: f64,
}

/// The sums of all classes.
#[derive(Default)]
pub(super) struct Classes(ByScript<Sum>);

impl Classes {
    /// Adds a request that gave an answer and has a class, a character count, and prompt tokens.
    pub(super) fn add(&mut self, row: &ProfileRow, prices: &Prices) {
        let (Some(script), Some(chars)) = (row.script, row.script_chars) else {
            return;
        };
        let usage = row.usage();
        let tokens = [
            usage.input_tokens,
            usage.cache_read_tokens,
            usage.cache_write_tokens,
        ]
        .into_iter()
        .flatten()
        .reduce(u64::saturating_add);
        let Some(tokens) = tokens.filter(|_| row.is_good() && chars > 0) else {
            return;
        };
        let sum = self.0.entry(script).or_default();
        sum.requests += 1;
        sum.chars = sum.chars.saturating_add(chars);
        sum.tokens = sum.tokens.saturating_add(tokens);
        let price = prices.lookup(&row.model, None);
        if let Some(price) = price.map(|p| p.at_time(row.ts).for_prompt(tokens)) {
            sum.priced_tokens = sum.priced_tokens.saturating_add(tokens);
            sum.priced_usd += tokens as f64 * price.input / 1_000_000.0;
        }
    }

    /// The English rate (tokens for each character of the Latin rows) and one row for each class.
    pub(super) fn rows(&self) -> (Option<f64>, Vec<ScriptRow>) {
        let english = self
            .0
            .get(&Script::Latin)
            .filter(|sum| sum.chars > 0)
            .map(|sum| sum.tokens as f64 / sum.chars as f64);
        let rows = self
            .0
            .iter()
            .map(|(script, sum)| ScriptRow {
                script: *script,
                requests: sum.requests,
                chars: sum.chars,
                tokens: sum.tokens,
                tokens_per_char: sum.tokens as f64 / sum.chars as f64,
                extra_cost_usd: english.and_then(|rate| extra_cost(sum, rate)),
            })
            .collect();
        (english, rows)
    }
}

/// Tokens above the English rate, at the mean input price of the priced tokens of the class.
fn extra_cost(sum: &Sum, english_rate: f64) -> Option<f64> {
    if sum.priced_tokens == 0 {
        return None;
    }
    let extra_tokens = sum.tokens as f64 - english_rate * sum.chars as f64;
    Some(extra_tokens * sum.priced_usd / sum.priced_tokens as f64)
}
