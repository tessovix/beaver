//! The shape of the Money view. The JSON output uses these field names.

use serde::Serialize;

use crate::profile::Script;

/// The use of one source of requests.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Used {
    /// Requests in the period.
    pub requests: u64,
    /// The sum of the known costs in USD.
    pub cost_usd: f64,
    /// Requests that gave an answer and have no price.
    pub unpriced_requests: u64,
    /// Requests with an error status (400 or higher). Only the proxy counts them.
    pub failed: u64,
}

/// What one source saved. `usd` is `None` when Beaver cannot know it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Saved {
    /// The name of the source.
    pub source: &'static str,
    /// USD. It can be negative.
    pub usd: Option<f64>,
    /// Requests that the value counts.
    pub requests: u64,
    /// What the value is, or why it is unknown.
    pub note: String,
}

/// One row of the table of script classes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScriptRow {
    /// The class of the user text.
    pub script: Script,
    /// Requests with this class.
    pub requests: u64,
    /// Characters that the class counts.
    pub chars: u64,
    /// Prompt tokens of those requests.
    pub tokens: u64,
    /// Prompt tokens for each character.
    pub tokens_per_char: f64,
    /// USD above the cost at the English rate. `None` without an English baseline or a price.
    pub extra_cost_usd: Option<f64>,
}

/// The whole Money view.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The period in days.
    pub days: u32,
    /// Requests of the proxy to a provider, not the local model.
    pub proxy: Used,
    /// Delegated requests.
    pub delegation: Used,
    /// List value of the agent logs. `None` if Beaver cannot read the logs.
    pub agent_logs: Option<Used>,
    /// One row for each source.
    pub saved: Vec<Saved>,
    /// Tokens for each character of English text: the Latin rows of the period.
    pub english_tokens_per_char: Option<f64>,
    /// One row for each class.
    pub scripts: Vec<ScriptRow>,
    /// The reference model of the settings.
    pub reference_model: Option<String>,
    /// The monthly fee of the settings.
    pub monthly_fee_usd: Option<f64>,
}

impl Saved {
    /// The row of the subagent shadow. It has no USD value, so no sum counts it. `shadow` is the
    /// difference in USD and the requests that it counts.
    pub fn subagent_shadow(shadow: Option<(f64, u64)>) -> Self {
        let (requests, note) = match shadow {
            Some((difference, requests)) => (
                requests,
                format!(
                    "Shadow only, not saved. The subagent tokens on the next cheaper model \
                     would cost {:.4} USD {}. Quality was not measured.",
                    difference.abs(),
                    if difference < 0.0 { "more" } else { "less" },
                ),
            ),
            None => (
                0,
                "unknown. No subagent request has a cheaper model.".to_owned(),
            ),
        };
        Self {
            source: "subagent_shadow",
            usd: None,
            requests,
            note,
        }
    }
}
