//! The shape of the meter output. The JSON output uses these field names.

use serde::Serialize;

use super::quota::Quota;
use super::shadow::SubagentShadow;

#[derive(Debug, Serialize)]
pub(super) struct Totals {
    pub(super) sessions: u64,
    pub(super) requests: u64,
    pub(super) user_prompts: u64,
    pub(super) cost_usd: f64,
    /// Requests that have no price and no recorded cost.
    pub(super) unpriced_requests: u64,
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
    /// A short part of the session id.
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
    /// `None` if the logs do not record a failed tool call.
    pub(super) errors: Option<u64>,
    /// Calls that a hook blocked. They are not in `errors`. Left out if 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub(super) hook_denied: u64,
    pub(super) est_result_tokens: u64,
}

/// The requests of one UTC hour.
#[derive(Debug, Serialize)]
pub(super) struct HourRow {
    /// Unix seconds of the start of the hour.
    pub(super) start: u64,
    pub(super) requests: u64,
    pub(super) tokens: u64,
    /// `None` if no request of the hour has a cost.
    pub(super) cost_usd: Option<f64>,
}

/// All numbers of one meter run. Shares are from 0 to 1.
#[derive(Debug, Serialize)]
pub struct Summary {
    pub(super) totals: Totals,
    pub(super) token_types: Vec<TokenType>,
    /// The part of the total cost that the agent recorded. It has no split by token type.
    #[serde(skip_serializing_if = "is_no_cost")]
    pub(super) recorded_cost_usd: f64,
    pub(super) cache_hit_share: f64,
    pub(super) models: Vec<ModelRow>,
    pub(super) main: Group,
    pub(super) subagents: Group,
    /// What the subagent requests would cost on a cheaper model. A calculation only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) subagent_shadow: Option<SubagentShadow>,
    pub(super) top_sessions: Vec<SessionRow>,
    pub(super) tools: Vec<ToolRow>,
    /// `None` if the logs do not record a failed tool call.
    pub(super) failure_loops: Option<u64>,
    /// All tool calls that a hook blocked. Left out if 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub(super) hook_denied_calls: u64,
    /// Requests whose speed is not "standard". Their price can be higher than the list price.
    pub(super) non_standard_speed_requests: u64,
    /// Requests with more than 1 iteration. Only their top level counters count.
    pub(super) multi_iteration_requests: u64,
    pub(super) unpriced_models: Vec<String>,
    /// Help for a model that has no price because Beaver does not know its seller.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) seller_note: Option<&'static str>,
    pub(super) files_read: u64,
    pub(super) unreadable_files: u64,
    pub(super) skipped_lines: u64,
    pub(super) entry_cap_reached: bool,
    /// Compressed log files that the meter did not read.
    #[serde(skip_serializing_if = "is_zero")]
    pub(super) compressed_files: u64,
    /// The newest quota snapshot of each limit.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) quota: Vec<Quota>,
    /// The hours with requests, the oldest first. They can include saved hours.
    pub(super) hours: Vec<HourRow>,
    /// Requests in `hours` that come from the saved hours file, not from the logs.
    #[serde(skip_serializing_if = "is_zero")]
    pub(super) saved_only_requests: u64,
    /// Beaver cannot read or write the saved hours file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) history_note: Option<&'static str>,
    /// The first request of each session. `None` if no session counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) startup: Option<super::startup::Startup>,
    /// Configured MCP servers (Claude Code only) with no call in the period. `None` if there is
    /// none. The logs cannot prove a cost for each server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) unused_mcp: Option<super::startup::UnusedMcp>,
    /// Skills and agents (Claude Code only) that each request lists and no line uses in the
    /// period. Tokens are an estimate. `None` if there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) unused_listings: Option<super::startup::UnusedListings>,
    /// What the tool results cost while they stay in the context. An estimate. `None` if no
    /// result has a cost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) carry: Option<super::carry::Carry>,
    /// The extra cost of a pause that lets the cache go cold. `None` if no cold restart exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) idle_gaps: Option<super::gaps::IdleGaps>,
    /// The context notices of the hook and the resets after them. `None` if no notice exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) nudges: Option<super::nudges::Nudges>,
    /// The subagent route in shadow mode. `None` if the route file is missing.
    pub(super) route_shadow: Option<super::route_shadow::RouteShadow>,
    pub(super) note: &'static str,
}

impl Summary {
    /// The list value of the logs in USD, and the requests that have no price.
    pub fn list_value(&self) -> (f64, u64) {
        (self.totals.cost_usd, self.totals.unpriced_requests)
    }
}

impl Summary {
    /// The shadow difference in USD and its requests: subagent cost minus the cost on a cheaper
    /// model. `None` if no subagent request has a cheaper model.
    pub fn shadow_difference(&self) -> Option<(f64, u64)> {
        let shadow = self.subagent_shadow.as_ref()?;
        Some((shadow.difference_usd, shadow.requests))
    }

    /// The hint about the subagent model, if the shadow difference is large.
    pub fn shadow_hint(&self) -> Option<&'static str> {
        self.subagent_shadow.as_ref()?.hint
    }
}

fn is_no_cost(usd: &f64) -> bool {
    *usd == 0.0
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}
