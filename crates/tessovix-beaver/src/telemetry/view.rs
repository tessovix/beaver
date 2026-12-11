//! The numbers that the payload reads from the meter summary. The summary has more fields: this
//! type keeps only these, and it keeps no name that the user chose, except model and tool names
//! that the payload then filters.

use serde::Deserialize;
use serde::de::IgnoredAny;

use super::savers::NoticeCounts;
use crate::meter::Summary;

/// The needed part of a meter summary.
#[derive(Debug, Default, Deserialize)]
pub(super) struct View {
    pub(super) totals: Totals,
    #[serde(default)]
    pub(super) token_types: Vec<TokenType>,
    #[serde(default)]
    pub(super) cache_hit_share: f64,
    #[serde(default)]
    pub(super) models: Vec<Model>,
    #[serde(default)]
    pub(super) subagents: Group,
    #[serde(default)]
    pub(super) tools: Vec<Tool>,
    #[serde(default)]
    pub(super) failure_loops: Option<u64>,
    #[serde(default)]
    pub(super) startup: Option<Startup>,
    #[serde(default)]
    pub(super) unused_mcp: Option<UnusedMcp>,
    #[serde(default)]
    pub(super) nudges: Option<NoticeCounts>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Totals {
    pub(super) requests: u64,
    pub(super) sessions: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct TokenType {
    pub(super) name: String,
    pub(super) tokens: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct Model {
    pub(super) model: String,
    pub(super) requests: u64,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Group {
    #[serde(default)]
    pub(super) requests: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct Tool {
    pub(super) name: String,
    pub(super) calls: u64,
    #[serde(default)]
    pub(super) errors: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Startup {
    pub(super) median_tokens: u64,
}

/// Only the number of servers: the names are dropped at once.
#[derive(Debug, Deserialize)]
pub(super) struct UnusedMcp {
    pub(super) servers: Vec<IgnoredAny>,
}

impl View {
    /// The needed part of `summary`. `None` if the summary does not have the expected shape.
    pub(super) fn of(summary: &Summary) -> Option<Self> {
        serde_json::from_value(serde_json::to_value(summary).ok()?).ok()
    }
}
