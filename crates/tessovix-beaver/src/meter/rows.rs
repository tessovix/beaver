//! The shape of the meter output. The JSON output uses these field names.

use serde::Serialize;

#[derive(Debug, Serialize)]
pub(super) struct Totals {
    pub(super) sessions: u64,
    pub(super) requests: u64,
    pub(super) user_prompts: u64,
    pub(super) cost_usd: f64,
}

#[derive(Debug, Serialize)]
pub(super) struct TokenType {
    pub(super) name: &'static str,
    pub(super) tokens: u64,
    pub(super) token_share: f64,
    pub(super) cost_usd: f64,
    pub(super) cost_share: f64,
}

/// A group of requests.
#[derive(Debug, Serialize)]
pub(super) struct Group {
    pub(super) requests: u64,
    pub(super) tokens: u64,
    /// `None` if no request of the group has a price.
    pub(super) cost_usd: Option<f64>,
    pub(super) cache_hit_share: f64,
}

#[derive(Debug, Serialize)]
pub(super) struct ModelRow {
    pub(super) model: String,
    #[serde(flatten)]
    pub(super) group: Group,
}

#[derive(Debug, Serialize)]
pub(super) struct SessionRow {
    /// The first characters of the session id.
    pub(super) session: String,
    pub(super) requests: u64,
    pub(super) prompts: u64,
    pub(super) cost_usd: Option<f64>,
    pub(super) cache_hit_share: f64,
    pub(super) mean_prompt_tokens: u64,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct ToolRow {
    pub(super) name: String,
    pub(super) calls: u64,
    pub(super) errors: u64,
    pub(super) est_result_tokens: u64,
}

/// All numbers of one meter run. Shares are from 0 to 1.
#[derive(Debug, Serialize)]
pub struct Summary {
    pub(super) totals: Totals,
    pub(super) token_types: Vec<TokenType>,
    pub(super) cache_hit_share: f64,
    pub(super) models: Vec<ModelRow>,
    pub(super) main: Group,
    pub(super) subagents: Group,
    pub(super) top_sessions: Vec<SessionRow>,
    pub(super) tools: Vec<ToolRow>,
    pub(super) failure_loops: u64,
    /// Requests whose speed is not "standard". Their price can be higher than the list price.
    pub(super) non_standard_speed_requests: u64,
    /// Requests with more than 1 iteration. Only their top level counters count.
    pub(super) multi_iteration_requests: u64,
    pub(super) unpriced_models: Vec<String>,
    pub(super) files_read: u64,
    pub(super) unreadable_files: u64,
    pub(super) skipped_lines: u64,
    pub(super) entry_cap_reached: bool,
    pub(super) note: &'static str,
}
