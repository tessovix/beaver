//! The JSON of a message or a part. Content text is measured, never kept.

use serde_json::Value;

use super::super::parse::{Request, Tokens, ToolResult, clean_name, recorded_cost, text_chars};
use crate::price::Seller;

/// One tool call of a message.
#[derive(Debug)]
pub(super) struct Call {
    pub(super) id: String,
    pub(super) name: String,
    /// `None` while the call runs.
    pub(super) result: Option<ToolResult>,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// The request of a message that has token counts. A message with no token and no cost is not a
/// request.
pub(super) fn request(message: &Value, session: &str, subagent: bool) -> Option<Request> {
    let tokens = message.get("tokens").filter(|t| t.is_object())?;
    let count = |value: Option<&Value>| value.and_then(Value::as_u64).unwrap_or(0);
    let cache = |key: &str| count(tokens.get("cache").and_then(|c| c.get(key)));
    // The input excludes the cache. The output excludes the reasoning tokens.
    let output = count(tokens.get("output")).saturating_add(count(tokens.get("reasoning")));
    let tokens = Tokens([
        count(tokens.get("input")),
        cache("write"),
        0,
        cache("read"),
        output,
    ]);
    let recorded_cost = recorded_cost(message.get("cost"));
    if tokens.total() == 0 && recorded_cost.is_none() {
        return None;
    }
    let model = message.get("model");
    let seller = model.and_then(|m| text(m, "providerID"));
    Some(Request {
        ts_ms: 0,
        recorded_cost,
        session: clean_name(Some(session)),
        model: clean_name(model.and_then(|m| text(m, "id"))),
        seller: seller.and_then(Seller::from_id),
        subagent,
        tokens,
        other_speed: false,
        many_iterations: false,
        effort: None,
    })
}

/// The tool calls in the `content` array of a message.
pub(super) fn inline_calls(message: &Value) -> Vec<Call> {
    let items = message.get("content").and_then(Value::as_array);
    items
        .into_iter()
        .flatten()
        .filter(|item| text(item, "type") == Some("tool"))
        .filter_map(|item| call(item, None))
        .collect()
}

/// The tool call of one item. `call_id` replaces the id of the item. `None`: no id.
pub(super) fn call(item: &Value, call_id: Option<&str>) -> Option<Call> {
    let id = call_id.or_else(|| text(item, "id"))?;
    Some(Call {
        id: id.to_owned(),
        name: clean_name(text(item, "name")),
        result: item.get("state").and_then(result),
    })
}

/// A call has a result when it is completed or failed.
fn result(state: &Value) -> Option<ToolResult> {
    let is_error = match text(state, "status")? {
        "completed" => false,
        "error" => true,
        _ => return None,
    };
    let message = state.get("error").and_then(|e| text(e, "message"));
    let message = message.filter(|_| is_error);
    let chars = message.map_or(0, |m| m.chars().count() as u64);
    Some(ToolResult {
        is_error,
        chars: text_chars(state.get("content")).saturating_add(chars),
        ..ToolResult::default()
    })
}
