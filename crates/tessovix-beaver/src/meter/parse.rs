//! One log line to the data that the meter counts. Content text is measured, never kept.

use serde::Deserialize;
use serde_json::Value;

use super::carry::program;
use super::quota::Quota;
use super::startup::listings::{self, Event};
use super::tasks::effort::Effort;
use super::time::parse_utc_ms;
use super::trace::{self, COMPACT_BOUNDARY, Item};
use crate::price::Seller;

/// Longest session id, model name or tool name that the meter keeps.
const MAX_NAME_CHARS: usize = 128;
/// Name for a session or model that the line does not give.
pub(super) const UNKNOWN: &str = "unknown";

/// Token counts in this order: new input, 5 minute write, 1 hour write, cache read, output.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Tokens(pub(super) [u64; 5]);

impl Tokens {
    pub(super) const CACHE_READ: usize = 3;
    const OUTPUT: usize = 4;

    pub(super) fn add(&mut self, other: Tokens) {
        for (sum, n) in self.0.iter_mut().zip(other.0) {
            *sum = sum.saturating_add(n);
        }
    }

    pub(super) fn total(&self) -> u64 {
        self.0.iter().fold(0, |sum, n| sum.saturating_add(*n))
    }

    /// All tokens that the model read: all types but the output.
    pub(super) fn prompt(&self) -> u64 {
        self.total() - self.output()
    }

    pub(super) fn output(&self) -> u64 {
        self.0[Self::OUTPUT]
    }

    fn from_usage(usage: &Value) -> Self {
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
pub(super) struct Request {
    /// The time of the line. The collector sets it.
    pub(super) ts_ms: u64,
    /// USD that the agent wrote in its log.
    pub(super) recorded_cost: Option<f64>,
    pub(super) session: String,
    pub(super) model: String,
    /// The seller of the model. `None`: the log names no seller that Beaver knows.
    pub(super) seller: Option<&'static Seller>,
    pub(super) subagent: bool,
    pub(super) tokens: Tokens,
    /// `usage.speed` has a value that is not "standard".
    pub(super) other_speed: bool,
    /// `usage.iterations` has more than 1 item.
    pub(super) many_iterations: bool,
    /// The reasoning effort of a Claude Code line. `None`: no known level.
    pub(super) effort: Option<Effort>,
}

/// The result of one tool call.
#[derive(Debug, Clone, Default)]
pub(super) struct ToolResult {
    pub(super) is_error: bool,
    pub(super) chars: u64,
    /// The time of the line of the result. The collector sets it.
    pub(super) ts_ms: u64,
    /// The session of the line of the result. The collector sets it.
    pub(super) session: String,
    /// The line is from a subagent. The Claude Code parser sets it.
    pub(super) subagent: bool,
}

/// A user prompt. A prompt with an id counts one time, also in a copy of its line.
#[derive(Debug)]
pub(super) struct Prompt(pub(super) Option<String>);

/// The part of a line that depends on its type.
#[derive(Debug)]
pub(super) enum Body {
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
pub(super) struct Entry {
    pub(super) ts_ms: u64,
    pub(super) session: String,
    pub(super) cwd: Option<String>,
    pub(super) body: Body,
    /// Events for the cost breakdown. Only a trace run gives them.
    pub(super) items: Vec<Item>,
    /// Skill and agent lists and uses. Only Claude Code lines give them.
    pub(super) listing: Vec<Event>,
}

/// A line that is not JSON, or a counted type without a valid time.
#[derive(Debug)]
pub(super) struct BadLine;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLine {
    #[serde(rename = "type")]
    kind: Option<String>,
    message: Option<Value>,
    request_id: Option<String>,
    session_id: Option<String>,
    is_sidechain: Option<bool>,
    is_meta: Option<bool>,
    timestamp: Option<String>,
    cwd: Option<String>,
    subtype: Option<String>,
    compact_metadata: Option<Value>,
    is_compact_summary: Option<bool>,
    attachment: Option<Value>,
    effort: Option<Value>,
}

/// Reads one JSONL line. `None` is a line type that the meter does not count. With `trace`, the
/// entry has the events of the cost breakdown.
pub(super) fn parse_line(line: &[u8], trace: bool) -> Result<Option<Entry>, BadLine> {
    // The parse error can quote the content of the line, so the meter drops it.
    let Ok(raw) = serde_json::from_slice::<RawLine>(line) else {
        return Err(BadLine);
    };
    let assistant = match raw.kind.as_deref() {
        Some("assistant") => true,
        Some("user") => false,
        Some("attachment") => return Ok(attachment(raw)),
        Some("system") if trace && raw.subtype.as_deref() == Some(COMPACT_BOUNDARY) => {
            return boundary(raw).map(Some);
        }
        _ => return Ok(None),
    };
    let Some(ts_ms) = raw.timestamp.as_deref().and_then(parse_utc_ms) else {
        return Err(BadLine);
    };
    let session = clean_name(raw.session_id.as_deref());
    let message = raw.message.unwrap_or_default();
    let sidechain = raw.is_sidechain.unwrap_or(false);
    let mut items = Vec::new();
    let listing;
    let body = if assistant {
        let request_id = raw.request_id.unwrap_or_default();
        let request = request(&message, &session, sidechain).map(|(id, mut data)| {
            data.effort = raw
                .effort
                .as_ref()
                .and_then(Value::as_str)
                .and_then(Effort::parse);
            ((id, request_id), data)
        });
        if trace {
            items.extend(request.iter().map(|(key, _)| Item::Request(key.clone())));
            items.extend(trace::calls(&message, ts_ms));
        }
        listing = listings::read::tool_uses(&message);
        Body::Assistant {
            request,
            tool_uses: tool_uses(&message),
        }
    } else {
        let content = message.get("content");
        listing = listings::read::commands(content);
        let prompt = !sidechain && !raw.is_meta.unwrap_or(false) && is_prompt(content);
        if trace {
            // The summary after a compaction is no prompt of the user.
            if prompt && !raw.is_compact_summary.unwrap_or(false) {
                items.push(Item::Prompt {
                    media: trace::media_of(content),
                    interrupt: trace::is_interrupt(content),
                    ts_ms,
                });
            }
            items.extend(trace::results(content));
        }
        Body::User {
            prompt: prompt.then_some(Prompt(None)),
            results: tool_results(content)
                .into_iter()
                .map(|(id, result)| {
                    let subagent = sidechain;
                    (id, ToolResult { subagent, ..result })
                })
                .collect(),
        }
    };
    Ok(Some(Entry {
        ts_ms,
        session,
        cwd: raw.cwd,
        body,
        items,
        listing,
    }))
}

/// The entry of a skill or agent list line of the main session. `None` for another line.
fn attachment(raw: RawLine) -> Option<Entry> {
    if raw.is_sidechain.unwrap_or(false) {
        return None;
    }
    let ts_ms = raw.timestamp.as_deref().and_then(parse_utc_ms)?;
    let event = listings::read::listing(raw.attachment.as_ref()?)?;
    Some(Entry {
        ts_ms,
        session: clean_name(raw.session_id.as_deref()),
        cwd: raw.cwd,
        body: Body::ListingOnly,
        items: Vec::new(),
        listing: vec![event],
    })
}

/// The entry of a compaction line.
fn boundary(raw: RawLine) -> Result<Entry, BadLine> {
    let Some(ts_ms) = raw.timestamp.as_deref().and_then(parse_utc_ms) else {
        return Err(BadLine);
    };
    Ok(Entry {
        ts_ms,
        session: clean_name(raw.session_id.as_deref()),
        cwd: raw.cwd,
        body: Body::TraceOnly,
        items: vec![trace::compaction(raw.compact_metadata.as_ref())],
        listing: Vec::new(),
    })
}

/// A name that is safe to print: no control characters, limited length.
pub(super) fn clean_name(name: Option<&str>) -> String {
    let clean: String = name
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    if clean.is_empty() {
        return UNKNOWN.to_owned();
    }
    clean
}

/// The message id and the request data, if the message has an id and usage.
fn request(message: &Value, session: &str, subagent: bool) -> Option<(String, Request)> {
    let id = message.get("id")?.as_str()?;
    let usage = message.get("usage").filter(|u| u.is_object())?;
    let model = message.get("model").and_then(Value::as_str);
    // Names such as `<synthetic>` mark lines that no model wrote.
    if model.is_some_and(|m| m.starts_with('<')) {
        return None;
    }
    let data = Request {
        ts_ms: 0,
        recorded_cost: None,
        session: session.to_owned(),
        model: clean_name(model),
        seller: None,
        subagent,
        tokens: Tokens::from_usage(usage),
        other_speed: usage
            .get("speed")
            .is_some_and(|s| !s.is_null() && s.as_str() != Some("standard")),
        many_iterations: usage
            .get("iterations")
            .and_then(Value::as_array)
            .is_some_and(|items| items.len() > 1),
        effort: None,
    };
    Some((id.to_owned(), data))
}

/// A cost that an agent recorded. Only a finite value above 0 counts.
pub(super) fn recorded_cost(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|cost| cost.is_finite() && *cost > 0.0)
}

pub(super) fn blocks(content: Option<&Value>) -> impl Iterator<Item = &Value> {
    content.and_then(Value::as_array).into_iter().flatten()
}

pub(super) fn is_type(block: &Value, kind: &str) -> bool {
    block.get("type").and_then(Value::as_str) == Some(kind)
}

/// (id, name, program of a `Bash` command) of each tool call block of a message.
pub(super) fn tool_uses(message: &Value) -> Vec<(String, String, Option<String>)> {
    blocks(message.get("content"))
        .filter(|b| is_type(b, "tool_use"))
        .filter_map(|b| {
            let id = b.get("id")?.as_str()?;
            let name = clean_name(b.get("name").and_then(Value::as_str));
            let program = program::of_call(b, &name);
            Some((id.to_owned(), name, program))
        })
        .collect()
}

/// True if the content has text and no tool result.
pub(super) fn is_prompt(content: Option<&Value>) -> bool {
    if content.is_some_and(Value::is_string) {
        return true;
    }
    blocks(content).any(|b| is_type(b, "text"))
        && !blocks(content).any(|b| is_type(b, "tool_result"))
}

/// (id of the call, result) of each tool result block.
pub(super) fn tool_results(content: Option<&Value>) -> Vec<(String, ToolResult)> {
    blocks(content)
        .filter(|b| is_type(b, "tool_result"))
        .filter_map(|b| {
            let id = b.get("tool_use_id")?.as_str()?;
            let result = ToolResult {
                is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                chars: text_chars(b.get("content")),
                ..ToolResult::default()
            };
            Some((id.to_owned(), result))
        })
        .collect()
}

/// Characters of a result: a string, or the text blocks of a list.
pub(super) fn text_chars(content: Option<&Value>) -> u64 {
    let chars = |s: &str| s.chars().count() as u64;
    if let Some(text) = content.and_then(Value::as_str) {
        return chars(text);
    }
    blocks(content)
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .map(chars)
        .sum()
}
