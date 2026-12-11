//! One log line to the data that the meter counts. Content text is measured, never kept.

mod content;
mod types;

use serde::Deserialize;
use serde_json::Value;

use super::startup::listings;
use super::tasks::effort::Effort;
use super::time::parse_utc_ms;
use super::trace::{self, COMPACT_BOUNDARY, Item};

pub(super) use content::{
    blocks, is_prompt, is_type, recorded_cost, text_chars, tool_results, tool_uses,
};
pub(super) use types::{BadLine, Body, Entry, Prompt, Request, Tokens, ToolResult};

/// Longest session id, model name or tool name that the meter keeps.
const MAX_NAME_CHARS: usize = 128;
/// Name for a session or model that the line does not give.
pub(super) const UNKNOWN: &str = "unknown";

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
