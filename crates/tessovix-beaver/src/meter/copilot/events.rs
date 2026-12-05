//! The user and tool events of a GitHub Copilot CLI log.

use serde_json::Value;

use super::super::parse::{Body, Prompt, ToolResult, clean_name, text_chars};
use super::text;

const NOTIFICATION_START: &str = "<system_notification>";
const NOTIFICATION_END: &str = "</system_notification>";

/// True if a sub-agent wrote the event.
pub(super) fn is_subagent(data: &Value) -> bool {
    text(data, "source").is_some_and(|s| s.starts_with("agent-"))
        || text(data, "parentToolCallId").is_some_and(|id| !id.is_empty())
}

/// A user message: a prompt if the user wrote it.
pub(super) fn user(data: &Value) -> Option<Body> {
    let source = text(data, "source").unwrap_or_default();
    let content = text(data, "content").unwrap_or_default().trim();
    let notification =
        content.starts_with(NOTIFICATION_START) && content.ends_with(NOTIFICATION_END);
    let prompt = (source.is_empty() || source == "user") && !is_subagent(data) && !notification;
    prompt.then(|| Body::User {
        prompt: Some(Prompt(None)),
        results: Vec::new(),
    })
}

pub(super) fn tool_start(data: &Value) -> Option<Body> {
    let id = text(data, "toolCallId")?;
    let name = clean_name(text(data, "toolName"));
    Some(Body::Assistant {
        request: None,
        tool_uses: vec![(id.to_owned(), name, None)],
    })
}

pub(super) fn tool_complete(data: &Value) -> Option<Body> {
    let id = text(data, "toolCallId")?;
    let content = data.get("result").and_then(|r| r.get("content"));
    let result = ToolResult {
        is_error: data.get("success").and_then(Value::as_bool) == Some(false),
        chars: text_chars(content),
        subagent: is_subagent(data),
        ..ToolResult::default()
    };
    Some(Body::User {
        prompt: None,
        results: vec![(id.to_owned(), result)],
    })
}
