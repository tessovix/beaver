//! The model list of each saved provider: which models it has, which are free, and their
//! prices. A provider gives the list, so it is untrusted input.
//!
//! No error message or log line holds a key.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::price::Price;

mod cache;
mod fetch;
mod parse;
mod update;

#[cfg(test)]
mod tests;

pub(crate) use cache::stamp;
pub use cache::{Cache, ModelsError, Stamp};
pub use fetch::{FetchError, TIMEOUT, Target, fetch};
pub(crate) use parse::is_id;
pub use update::{PlanError, plan, save, spawn_updates, update_due};

/// Beaver gets a list again after this time.
pub const REFRESH_MS: u64 = 6 * 3_600_000;
/// "Free only" does not accept a list that is older than this.
pub const STALE_MS: u64 = 24 * 3_600_000;

/// One model of a provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// True only if the list shows that the model costs nothing.
    pub free: bool,
    /// USD for 1 million input tokens.
    pub input: Option<f64>,
    /// USD for 1 million output tokens.
    pub output: Option<f64>,
    /// USD for 1 million tokens from the cache.
    pub cache_read: Option<f64>,
    /// USD for 1 million tokens into the cache.
    pub cache_write: Option<f64>,
}

impl Model {
    /// The price of the model. `None`: the list gives no full price.
    fn price(&self) -> Option<Price> {
        if self.free {
            return Some(Price::flat([0.0; 4]));
        }
        let valid = |price: f64| price.is_finite() && price >= 0.0;
        let input = self.input.filter(|p| valid(*p))?;
        let output = self.output.filter(|p| valid(*p))?;
        // With no cache price, the tokens count as input.
        let cached = |price: Option<f64>| price.filter(|p| valid(*p)).unwrap_or(input);
        Some(Price::flat([
            input,
            cached(self.cache_read),
            cached(self.cache_write),
            output,
        ]))
    }
}

/// The list of one provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelList {
    /// The base address that gave the list. A list of a different address is not used.
    pub base_url: String,
    /// The time of the last try (Unix milliseconds).
    pub attempted_ms: u64,
    /// The time of the last good list. `None`: no try gave a list.
    pub fetched_ms: Option<u64>,
    /// Why the last try failed.
    pub error: Option<String>,
    /// The models by their ids.
    pub models: BTreeMap<String, Model>,
}

impl ModelList {
    /// True if the list is not older than [`STALE_MS`] at the time `now_ms`.
    pub fn is_fresh(&self, now_ms: u64) -> bool {
        let age = self.fetched_ms.and_then(|at| now_ms.checked_sub(at));
        age.is_some_and(|age| age <= STALE_MS)
    }

    /// True if Beaver must get the list of `base_url` again. At the start of the program, the
    /// age of the good list counts. Later, the age of the last try counts.
    pub fn is_due(&self, base_url: &str, now_ms: u64, at_start: bool) -> bool {
        let last = if at_start {
            self.fetched_ms
        } else {
            Some(self.attempted_ms)
        };
        let age = last.and_then(|at| now_ms.checked_sub(at));
        self.base_url != base_url || age.is_none_or(|age| age >= REFRESH_MS)
    }

    /// True if the list has the model with exactly this id, and the model is free.
    pub fn is_free(&self, id: &str) -> bool {
        self.models.get(id).is_some_and(|model| model.free)
    }

    /// The price of the model with exactly this id.
    pub fn price(&self, id: &str) -> Option<Price> {
        self.models.get(id)?.price()
    }
}
