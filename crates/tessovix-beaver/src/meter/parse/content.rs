//! Readers of the content blocks of a message: tool calls, tool results, and prompts.

use serde_json::Value;

use super::super::carry::program;
use super::{ToolResult, clean_name};

/// A cost that an agent recorded. Only a finite value above 0 counts.
pub(in crate::meter) fn recorded_cost(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|cost| cost.is_finite() && *cost > 0.0)
}

pub(in crate::meter) fn blocks(content: Option<&Value>) -> impl Iterator<Item = &Value> {
    content.and_then(Value::as_array).into_iter().flatten()
}

pub(in crate::meter) fn is_type(block: &Value, kind: &str) -> bool {
    block.get("type").and_then(Value::as_str) == Some(kind)
}

/// (id, name, program of a `Bash` command) of each tool call block of a message.
pub(in crate::meter) fn tool_uses(message: &Value) -> Vec<(String, String, Option<String>)> {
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
pub(in crate::meter) fn is_prompt(content: Option<&Value>) -> bool {
    if content.is_some_and(Value::is_string) {
        return true;
    }
    blocks(content).any(|b| is_type(b, "text"))
        && !blocks(content).any(|b| is_type(b, "tool_result"))
}

/// (id of the call, result) of each tool result block.
pub(in crate::meter) fn tool_results(content: Option<&Value>) -> Vec<(String, ToolResult)> {
    blocks(content)
        .filter(|b| is_type(b, "tool_result"))
        .filter_map(|b| {
            let id = b.get("tool_use_id")?.as_str()?;
            let is_error = b.get("is_error").and_then(Value::as_bool).unwrap_or(false);
            let result = ToolResult {
                is_error,
                hook_denied: is_error && is_hook_denial(b.get("content")),
                chars: text_chars(b.get("content")),
                ..ToolResult::default()
            };
            Some((id.to_owned(), result))
        })
        .collect()
}

/// True if the first text of a result is a denial of a hook (`PreToolUse:` ... `hook error`).
fn is_hook_denial(content: Option<&Value>) -> bool {
    let first = content.and_then(|c| match c {
        Value::String(text) => Some(text.as_str()),
        _ => blocks(content).find_map(|b| b.get("text").and_then(Value::as_str)),
    });
    first.is_some_and(|text| {
        text.trim_start().starts_with("PreToolUse:") && text.contains("hook error")
    })
}

/// Characters of a result: a string, or the text blocks of a list.
pub(in crate::meter) fn text_chars(content: Option<&Value>) -> u64 {
    let chars = |s: &str| s.chars().count() as u64;
    if let Some(text) = content.and_then(Value::as_str) {
        return chars(text);
    }
    blocks(content)
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .map(chars)
        .sum()
}
