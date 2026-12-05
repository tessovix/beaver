//! The public monthly catalog of freellmapi (MIT, github.com/tashfeenahmed/freellmapi): which
//! providers have free models. The catalog is signed, and it is still untrusted input.
//!
//! Beaver gets it only when the web page asks. The request has no key and no data of the user.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

mod cache;
mod fetch;
mod parse;
mod table;

#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;

pub use cache::{Cache, CacheError, DUE_MS, GAP_MS, claim, path, record};
pub use fetch::{FetchError, Reply, TIMEOUT, fetch};
pub use parse::{CatalogError, accept};
pub use table::{ROWS, Row, Suggestion, Training, UNCHECKED, by_base_url, suggestions};

/// The address of the catalog.
pub const URL: &str = "https://api.freellmapi.co/v1/latest";
/// The Ed25519 public key that signs the catalog, from `server/src/services/catalog-sync.ts` of
/// freellmapi.
pub const PINNED_KEY: [u8; 32] = [
    0xab, 0xdc, 0xaf, 0xe3, 0xed, 0xc4, 0x7b, 0x23, 0x07, 0x2a, 0xc7, 0xd5, 0x60, 0x18, 0x64, 0x73,
    0x3d, 0x65, 0x62, 0x02, 0x17, 0x49, 0x47, 0x87, 0x36, 0x73, 0x7a, 0xb4, 0xd8, 0x18, 0x5f, 0x79,
];
/// The largest catalog that Beaver reads.
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Where the catalog comes from, and the key that must sign it.
#[derive(Debug, Clone)]
pub struct Source {
    /// The address of the catalog.
    pub url: String,
    /// The Ed25519 public key.
    pub key: [u8; 32],
}

impl Source {
    /// The service of freellmapi with [`PINNED_KEY`].
    pub fn pinned() -> Self {
        Self {
            url: URL.to_owned(),
            key: PINNED_KEY,
        }
    }
}

/// The free limits of a model. `None`: the catalog gives no number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    /// Requests for each minute.
    pub rpm: Option<u64>,
    /// Requests for each day.
    pub rpd: Option<u64>,
    /// Tokens for each minute.
    pub tpm: Option<u64>,
    /// Tokens for each day.
    pub tpd: Option<u64>,
}

/// One enabled chat model of the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// The id that the provider uses.
    pub id: String,
    /// The name that the catalog shows.
    pub name: String,
    /// The context window in tokens.
    pub context: Option<u64>,
    /// The free limits.
    pub limits: Limits,
    /// True if the catalog says that the model calls tools.
    pub tools: bool,
}

/// The parts of a catalog that Beaver keeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// A date and a build id, for example `2026.11.30.516bad`.
    pub version: String,
    /// The tier of the catalog, for example `monthly`.
    pub tier: String,
    /// The models of each platform id, in the order of their ids.
    pub platforms: BTreeMap<String, Vec<Model>>,
}
