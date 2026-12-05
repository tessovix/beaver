//! Per-model price table (USD per million tokens), matched by model-name substring. Some rows
//! belong to one seller ([`Seller`]): they apply only at that seller, to the full model name.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::usage::Usage;

mod derived;
mod peak;
mod seller;

pub use derived::{RowCosts, row_costs};
pub use seller::Seller;

/// File name of the optional override table inside the data dir.
pub const PRICES_FILE: &str = "prices.json";

/// USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Price {
    pub input: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub output: f64,
    /// Higher prices for a long prompt. `None`: one price for each length.
    #[serde(default)]
    pub long_prompt: Option<LongPrompt>,
    /// The peak hours of the seller. Only a row of a seller can have them.
    #[serde(skip)]
    peak: Option<&'static peak::PeakHours>,
}

/// The higher price tier of a model that has a price by prompt length.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct LongPrompt {
    /// A request pays the higher prices when its prompt has more tokens than this.
    pub above_tokens: u64,
    /// Factor on each price.
    pub factor: f64,
    /// A different factor on the output price. `None`: `factor`.
    #[serde(default)]
    pub output_factor: Option<f64>,
}

impl Price {
    /// Fixed prices: input, cache read, cache write, output.
    pub(crate) fn flat([input, cache_read, cache_write, output]: [f64; 4]) -> Self {
        Self {
            input,
            cache_read,
            cache_write,
            output,
            long_prompt: None,
            peak: None,
        }
    }

    /// Cost in USD of one request at the time `ts_ms`; `None` when no usage was observed.
    pub fn cost(&self, u: &Usage, ts_ms: u64) -> Option<f64> {
        if u.input_tokens.is_none()
            && u.cache_read_tokens.is_none()
            && u.cache_write_tokens.is_none()
            && u.output_tokens.is_none()
        {
            return None;
        }
        let prompt = [u.input_tokens, u.cache_read_tokens, u.cache_write_tokens]
            .into_iter()
            .flatten()
            .fold(0, u64::saturating_add);
        let p = self.at_time(ts_ms).for_prompt(prompt);
        let m = |n: Option<u64>, per_m: f64| n.unwrap_or(0) as f64 * per_m;
        let total = m(u.input_tokens, p.input)
            + m(u.cache_read_tokens, p.cache_read)
            + m(u.cache_write_tokens, p.cache_write)
            + m(u.output_tokens, p.output);
        Some(total / 1_000_000.0)
    }

    /// The prices of one request at the time `ts_ms` (Unix milliseconds).
    pub fn at_time(&self, ts_ms: u64) -> Self {
        let factor = self.peak.map_or(1.0, |peak| peak.factor_at(ts_ms));
        Self {
            peak: None,
            ..self.scaled(factor, factor)
        }
    }

    /// Each price times `factor`, and the output price times `output_factor`.
    fn scaled(&self, factor: f64, output_factor: f64) -> Self {
        Self {
            input: self.input * factor,
            cache_read: self.cache_read * factor,
            cache_write: self.cache_write * factor,
            output: self.output * output_factor,
            ..*self
        }
    }

    /// The prices of one request with `prompt_tokens` (new input, cache read, cache write).
    pub fn for_prompt(&self, prompt_tokens: u64) -> Self {
        let Some(long) = self.long_prompt else {
            return *self;
        };
        if prompt_tokens <= long.above_tokens {
            return *self;
        }
        Self {
            long_prompt: None,
            ..self.scaled(long.factor, long.output_factor.unwrap_or(long.factor))
        }
    }
}

// Defaults are list prices (input, cache_read, cache_write, output); override any of them in
// `prices.json`. Claude 5.x rows checked against Anthropic's pricing page on 2026-11-20
// (cache_write = 5-minute write; the Haiku 5.5 row is the tier up to 100k prompt tokens). The
// generic rows cover older models. GPT rows checked against developers.openai.com on 2026-11-30
// (cache_write = 30-minute write; where the page shows no cached or write price, the row has the
// input price).
const DEFAULTS: [(&str, [f64; 4]); 30] = [
    ("opus-5", [4.0, 0.20, 5.0, 20.0]),
    ("sonnet-5", [2.0, 0.10, 2.5, 10.0]),
    ("haiku-5", [0.10, 0.01, 0.125, 0.50]),
    ("opus", [5.0, 0.50, 6.25, 25.0]),
    ("sonnet", [3.0, 0.30, 3.75, 15.0]),
    ("haiku", [1.0, 0.10, 1.25, 5.0]),
    ("gpt-6.2-astra", [8.0, 0.40, 10.0, 40.0]),
    ("gpt-6.2-sol", [2.0, 0.10, 2.5, 10.0]),
    ("gpt-6.1-sol", [2.0, 0.10, 2.5, 10.0]),
    ("gpt-6.1-terra", [1.0, 0.05, 1.25, 5.0]),
    ("gpt-6-astra", [10.0, 1.0, 12.5, 50.0]),
    ("gpt-6-sol", [2.0, 0.20, 2.5, 10.0]),
    ("gpt-6-luna", [0.10, 0.01, 0.125, 0.50]),
    // The promotion price ended on 2026-11-30. Older requests get this price too.
    ("gpt-5.6-sol", [5.0, 0.50, 6.25, 30.0]),
    ("gpt-5.6-terra", [2.0, 0.20, 2.5, 12.0]),
    ("gpt-5.6-luna", [0.20, 0.02, 0.25, 1.20]),
    ("gpt-5.5", [5.0, 0.50, 5.0, 30.0]),
    ("gpt-5.5-pro", [30.0, 30.0, 30.0, 180.0]),
    ("gpt-5.4", [2.5, 0.25, 2.5, 15.0]),
    ("gpt-5.4-pro", [30.0, 30.0, 30.0, 180.0]),
    ("gpt-5.4-mini", [0.75, 0.075, 0.75, 4.5]),
    ("gpt-5.4-nano", [0.20, 0.02, 0.20, 1.25]),
    ("gpt-5.3-codex", [1.75, 0.175, 1.75, 14.0]),
    ("gpt-5.2", [1.75, 0.175, 1.75, 14.0]),
    ("gpt-5.2-pro", [21.0, 21.0, 21.0, 168.0]),
    ("gpt-5.1", [1.25, 0.125, 1.25, 10.0]),
    ("gpt-5", [1.25, 0.125, 1.25, 10.0]),
    ("gpt-5-mini", [0.25, 0.025, 0.25, 2.0]),
    ("gpt-5-nano", [0.05, 0.005, 0.05, 0.40]),
    ("gpt-5-pro", [15.0, 15.0, 15.0, 120.0]),
];

/// The Claude row with a price by prompt length (checked on 2026-11-29).
const HAIKU_LONG: (&str, LongPrompt) = (
    "haiku-5",
    LongPrompt {
        above_tokens: 100_000,
        factor: 5.0,
        output_factor: None,
    },
);

/// The long prompt tier of the GPT rows in [`GPT_LONG_ROWS`] (checked on 2026-11-30).
const GPT_LONG: LongPrompt = LongPrompt {
    above_tokens: 272_000,
    factor: 2.0,
    output_factor: Some(1.5),
};

const GPT_LONG_ROWS: [&str; 14] = [
    "gpt-6.2-astra",
    "gpt-6.2-sol",
    "gpt-6.1-sol",
    "gpt-6.1-terra",
    "gpt-6-astra",
    "gpt-6-sol",
    "gpt-6-luna",
    "gpt-5.6-sol",
    "gpt-5.6-terra",
    "gpt-5.6-luna",
    "gpt-5.5",
    "gpt-5.5-pro",
    "gpt-5.4",
    "gpt-5.4-pro",
];

fn default_long_prompt(key: &str) -> Option<LongPrompt> {
    if key == HAIKU_LONG.0 {
        return Some(HAIKU_LONG.1);
    }
    GPT_LONG_ROWS.contains(&key).then_some(GPT_LONG)
}

/// Name parts of a GPT model that has its own price.
const GPT_SIZES: [&str; 3] = ["-mini", "-nano", "-pro"];

/// True if `model` holds `key`. A GPT key does not match where the name continues with a longer
/// version number (`gpt-5.7` is not `gpt-5`) or with a size that the key does not have.
fn matches(model: &str, key: &str) -> bool {
    // Variants of a model that a seller row names have other prices.
    if Seller::any_sells(key) {
        return model == key;
    }
    if !key.starts_with("gpt-") {
        return model.contains(key);
    }
    model.match_indices(key).any(|(at, _)| {
        let rest = &model[at + key.len()..];
        let version = rest.strip_prefix('.').unwrap_or(rest);
        let longer_version = version.starts_with(|c: char| c.is_ascii_digit());
        !longer_version && !GPT_SIZES.iter().any(|size| rest.contains(size))
    })
}

/// Price table for each seller, with the prices of the user; the longest matching key wins.
#[derive(Debug, Clone)]
pub struct Prices {
    entries: BTreeMap<String, Price>,
}

impl Default for Prices {
    fn default() -> Self {
        let entries = DEFAULTS
            .iter()
            .map(|(k, [i, r, w, o])| {
                let p = Price {
                    input: *i,
                    cache_read: *r,
                    cache_write: *w,
                    output: *o,
                    long_prompt: default_long_prompt(k),
                    peak: None,
                };
                ((*k).to_owned(), p)
            })
            .collect();
        Self { entries }
    }
}

impl Prices {
    /// Defaults overlaid with `overrides_json` (`{"substring": {input, cache_read, ...}}`).
    pub fn with_overrides(overrides_json: &str) -> Result<Self, serde_json::Error> {
        let extra: BTreeMap<String, Price> = serde_json::from_str(overrides_json)?;
        let mut p = Self::default();
        p.entries
            .extend(extra.into_iter().map(|(k, v)| (k.to_lowercase(), v)));
        Ok(p)
    }

    /// Defaults plus `<dir>/prices.json` if present; a broken file is warned about and ignored.
    pub fn load(dir: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(dir.join(PRICES_FILE)) else {
            return Self::default();
        };
        Self::with_overrides(&text).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "ignoring invalid prices.json");
            Self::default()
        })
    }

    /// Price of `model` at `seller` (longest matching key), `None` for unknown models. A `seller`
    /// of `None` is a seller that Beaver does not know.
    pub fn lookup(&self, model: &str, seller: Option<&'static Seller>) -> Option<Price> {
        let model = model.to_lowercase();
        // A price of the user replaces the row of the seller with the same name.
        let own = seller
            .and_then(|seller| seller.row(&model))
            .filter(|(name, _)| !self.entries.contains_key(*name));
        self.entries
            .iter()
            .filter(|(k, _)| matches(&model, k))
            .map(|(k, p)| (k.as_str(), *p))
            .chain(own)
            .max_by_key(|(k, _)| k.len())
            .map(|(_, p)| p)
    }

    /// Cost in USD of a request to `seller` at the time `ts_ms` (Unix milliseconds); `None` for
    /// an unknown model or when no usage was observed.
    pub fn cost(
        &self,
        model: &str,
        seller: Option<&'static Seller>,
        u: &Usage,
        ts_ms: u64,
    ) -> Option<f64> {
        self.lookup(model, seller)?.cost(u, ts_ms)
    }
}

#[cfg(test)]
mod tests;
