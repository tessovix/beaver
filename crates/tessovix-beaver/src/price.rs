//! Per-model price table (USD per million tokens), matched by model-name substring.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::usage::Usage;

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
}

/// The higher price tier of a model that has a price by prompt length.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct LongPrompt {
    /// A request pays the higher prices when its prompt has more tokens than this.
    pub above_tokens: u64,
    /// Factor on each of the four prices.
    pub factor: f64,
}

impl Price {
    /// The prices of one request with `prompt_tokens` (new input, cache read, cache write).
    pub fn for_prompt(&self, prompt_tokens: u64) -> Self {
        let Some(long) = self.long_prompt else {
            return *self;
        };
        if prompt_tokens <= long.above_tokens {
            return *self;
        }
        Self {
            input: self.input * long.factor,
            cache_read: self.cache_read * long.factor,
            cache_write: self.cache_write * long.factor,
            output: self.output * long.factor,
            long_prompt: None,
        }
    }
}

// Defaults are list prices (input, cache_read, cache_write, output); override any of them in
// `prices.json`. Claude 5.x rows checked against Anthropic's pricing page on 2026-11-20
// (cache_write = 5-minute write; the Haiku 5.5 row is the tier up to 100k prompt tokens). The
// generic rows cover older models; GPT rows are still unchecked.
const DEFAULTS: [(&str, [f64; 4]); 8] = [
    ("opus-5", [4.0, 0.20, 5.0, 20.0]),
    ("sonnet-5", [2.0, 0.10, 2.5, 10.0]),
    ("haiku-5", [0.10, 0.01, 0.125, 0.50]),
    ("opus", [5.0, 0.50, 6.25, 25.0]),
    ("sonnet", [3.0, 0.30, 3.75, 15.0]),
    ("haiku", [1.0, 0.10, 1.25, 5.0]),
    ("gpt-5-mini", [0.25, 0.025, 0.0, 2.0]),
    ("gpt-5", [1.25, 0.125, 0.0, 10.0]),
];

/// The one row with a price by prompt length (checked on 2026-11-29).
const LONG_PROMPT: (&str, LongPrompt) = (
    "haiku-5",
    LongPrompt {
        above_tokens: 100_000,
        factor: 5.0,
    },
);

/// Price table; the longest matching substring wins.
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
                    long_prompt: (*k == LONG_PROMPT.0).then_some(LONG_PROMPT.1),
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

    /// Price of `model` (longest matching key), `None` for unknown models.
    pub fn lookup(&self, model: &str) -> Option<&Price> {
        let model = model.to_lowercase();
        self.entries
            .iter()
            .filter(|(k, _)| model.contains(k.as_str()))
            .max_by_key(|(k, _)| k.len())
            .map(|(_, p)| p)
    }

    /// Cost in USD; `None` for an unknown model or when no usage was observed.
    pub fn cost(&self, model: &str, u: &Usage) -> Option<f64> {
        let p = self.lookup(model)?;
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
        let p = p.for_prompt(prompt);
        let m = |n: Option<u64>, per_m: f64| n.unwrap_or(0) as f64 * per_m;
        let total = m(u.input_tokens, p.input)
            + m(u.cache_read_tokens, p.cache_read)
            + m(u.cache_write_tokens, p.cache_write)
            + m(u.output_tokens, p.output);
        Some(total / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_substring_wins() {
        let p = Prices::default();
        assert_eq!(p.lookup("gpt-5-mini-2025").map(|x| x.input), Some(0.25));
        assert_eq!(p.lookup("gpt-5.1-codex").map(|x| x.input), Some(1.25));
        assert_eq!(p.lookup("claude-opus-4-5").map(|x| x.output), Some(25.0));
        assert_eq!(p.lookup("claude-opus-5-5").map(|x| x.output), Some(20.0));
        assert_eq!(
            p.lookup("claude-sonnet-5-5").map(|x| x.cache_read),
            Some(0.10)
        );
    }

    #[test]
    fn unknown_model_is_none() {
        let u = Usage {
            input_tokens: Some(10),
            ..Usage::default()
        };
        assert_eq!(Prices::default().cost("llama-3", &u), None);
    }

    #[test]
    fn cost_sums_all_buckets() {
        let u = Usage {
            input_tokens: Some(1_000_000),
            cache_read_tokens: Some(1_000_000),
            cache_write_tokens: Some(1_000_000),
            output_tokens: Some(1_000_000),
            error: None,
        };
        let c = Prices::default().cost("claude-sonnet-4", &u).unwrap();
        assert!((c - (3.0 + 0.3 + 3.75 + 15.0)).abs() < 1e-9);
        assert_eq!(Prices::default().cost("sonnet", &Usage::default()), None);
    }

    #[test]
    fn haiku_5_costs_five_times_more_above_100k_prompt_tokens() {
        // The prompt is new input + cache read + cache write. Output does not count.
        let usage = |input| Usage {
            input_tokens: Some(input),
            cache_read_tokens: Some(60_000),
            cache_write_tokens: Some(20_000),
            output_tokens: Some(1_000_000),
            error: None,
        };
        let cost = |u: Usage| Prices::default().cost("claude-haiku-5-5", &u).unwrap();
        let at_limit = (20_000.0 * 0.10 + 60_000.0 * 0.01 + 20_000.0 * 0.125) / 1e6 + 0.50;
        assert!((cost(usage(20_000)) - at_limit).abs() < 1e-9);
        let above = (20_001.0 * 0.50 + 60_000.0 * 0.05 + 20_000.0 * 0.625) / 1e6 + 2.50;
        assert!((cost(usage(20_001)) - above).abs() < 1e-9);
    }

    #[test]
    fn other_models_and_plain_overrides_have_one_price() {
        let p = Prices::default();
        let sonnet = *p.lookup("claude-sonnet-5-5").unwrap();
        assert_eq!(sonnet.for_prompt(900_000), sonnet);
        let json = r#"{"haiku-5":{"input":1,"cache_read":1,"cache_write":1,"output":1}}"#;
        let p = Prices::with_overrides(json).unwrap();
        let haiku = *p.lookup("claude-haiku-5-5").unwrap();
        assert_eq!(haiku.for_prompt(900_000), haiku);
    }

    #[test]
    fn override_replaces_and_adds() {
        let json = r#"{"sonnet":{"input":1,"cache_read":1,"cache_write":1,"output":1},
                       "Llama":{"input":0,"cache_read":0,"cache_write":0,"output":0}}"#;
        let p = Prices::with_overrides(json).unwrap();
        assert_eq!(p.lookup("claude-sonnet").map(|x| x.input), Some(1.0));
        assert_eq!(p.lookup("llama-3").map(|x| x.output), Some(0.0));
        assert_eq!(p.lookup("claude-haiku").map(|x| x.input), Some(1.0));
        assert!(Prices::with_overrides("nope").is_err());
    }

    #[test]
    fn load_reads_file_and_survives_garbage() {
        let dir = std::env::temp_dir().join(format!("beaver-price-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(PRICES_FILE), "garbage").unwrap();
        assert!(Prices::load(&dir).lookup("opus").is_some());
        std::fs::write(
            dir.join(PRICES_FILE),
            r#"{"opus":{"input":9,"cache_read":0,"cache_write":0,"output":0}}"#,
        )
        .unwrap();
        assert_eq!(
            Prices::load(&dir).lookup("opus").map(|x| x.input),
            Some(9.0)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
