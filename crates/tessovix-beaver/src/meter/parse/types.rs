//! The data types of one parsed log line.

use serde_json::Value;

use super::super::quota::Quota;
use super::super::startup::listings::Event;
use super::super::tasks::effort::Effort;
use super::super::trace::Item;
use crate::price::Seller;

/// Token counts in this order: new input, 5 minute write, 1 hour write, cache read, output.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::meter) struct Tokens(pub(in crate::meter) [u64; 5]);

impl Tokens {
    pub(in crate::meter) const CACHE_READ: usize = 3;
    const OUTPUT: usize = 4;

    pub(in crate::meter) fn add(&mut self, other: Tokens) {
        for (sum, n) in self.0.iter_mut().zip(other.0) {
            *sum = sum.saturating_add(n);
        }
    }

    pub(in crate::meter) fn total(&self) -> u64 {
        self.0.iter().fold(0, |sum, n| sum.saturating_add(*n))
    }

    /// All tokens that the model read: all types but the output.
    pub(in crate::meter) fn prompt(&self) -> u64 {
        self.total() - self.output()
    }

    pub(in crate::meter) fn output(&self) -> u64 {
        self.0[Self::OUTPUT]
    }

    pub(super) fn from_usage(usage: &Value) -> Self {
        let count = |v: &Value, key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0);
        let (write_5m, write_1h) = match usage.get("cache_creation").filter(|c| c.is_object()) {
            Some(split) => (
                count(split, "ephemeral_5m_input_tokens"),
                count(split, "ephemeral_1h_input_tokens"),
            ),
            None => (count(usage, "cache_creation_input_tokens"), 0),
        };
        Self([
            count(usage, "input_tokens"),
            write_5m,
            write_1h,
            count(usage, "cache_read_input_tokens"),
            count(usage, "output_tokens"),
        ])
    }
}

/// One model request.
#[derive(Debug, Clone)]
pub(in crate::meter) struct Request {
    /// The time of the line. The collector sets it.
    pub(in crate::meter) ts_ms: u64,
    /// USD that the agent wrote in its log.
    pub(in crate::meter) recorded_cost: Option<f64>,
    pub(in crate::meter) session: String,
    pub(in crate::meter) model: String,
    /// The seller of the model. `None`: the log names no seller that Beaver knows.
    pub(in crate::meter) seller: Option<&'static Seller>,
    pub(in crate::meter) subagent: bool,
    pub(in crate::meter) tokens: Tokens,
    /// `usage.speed` has a value that is not "standard".
    pub(in crate::meter) other_speed: bool,
    /// `usage.iterations` has more than 1 item.
    pub(in crate::meter) many_iterations: bool,
    /// The reasoning effort of a Claude Code line. `None`: no known level.
    pub(in crate::meter) effort: Option<Effort>,
}

/// The result of one tool call.
#[derive(Debug, Clone, Default)]
pub(in crate::meter) struct ToolResult {
    pub(in crate::meter) is_error: bool,
    /// The error text is a denial of a hook. The text itself is never kept.
    pub(in crate::meter) hook_denied: bool,
    pub(in crate::meter) chars: u64,
    /// The time of the line of the result. The collector sets it.
    pub(in crate::meter) ts_ms: u64,
    /// The session of the line of the result. The collector sets it.
    pub(in crate::meter) session: String,
    /// The line is from a subagent. The Claude Code parser sets it.
    pub(in crate::meter) subagent: bool,
}

/// A user prompt. A prompt with an id counts one time, also in a copy of its line.
#[derive(Debug)]
pub(in crate::meter) struct Prompt(pub(in crate::meter) Option<String>);

/// The part of a line that depends on its type.
#[derive(Debug)]
pub(in crate::meter) enum Body {
    Assistant {
        /// Key (`message.id`, `requestId`) and data, if the line has usage.
        request: Option<((String, String), Request)>,
        /// (id, name, program of a `Bash` command) of each tool call.
        tool_uses: Vec<(String, String, Option<String>)>,
    },
    User {
        prompt: Option<Prompt>,
        /// (tool call id, result).
        results: Vec<(String, ToolResult)>,
    },
    /// Account data of a Codex line. A copy of a request does not replace the first one.
    Usage {
        /// Key and data of the request.
        request: Option<((String, String), Request)>,
        quota: Option<Quota>,
    },
    /// A line that only the cost breakdown reads.
    TraceOnly,
    /// A line that only the skill and agent lists read.
    ListingOnly,
}

/// A line that the meter counts.
#[derive(Debug)]
pub(in crate::meter) struct Entry {
    pub(in crate::meter) ts_ms: u64,
    pub(in crate::meter) session: String,
    pub(in crate::meter) cwd: Option<String>,
    pub(in crate::meter) body: Body,
    /// Events for the cost breakdown. Only a trace run gives them.
    pub(in crate::meter) items: Vec<Item>,
    /// Skill and agent lists and uses. Only Claude Code lines give them.
    pub(in crate::meter) listing: Vec<Event>,
}

/// A line that is not JSON, or a counted type without a valid time.
#[derive(Debug)]
pub(in crate::meter) struct BadLine;
