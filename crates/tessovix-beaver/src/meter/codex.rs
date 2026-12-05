//! One line of a Codex log to the data that the meter counts. Content text is measured, never
//! kept.

mod usage;

#[cfg(test)]
mod activity_tests;
#[cfg(test)]
mod tests;

use serde::Deserialize;
use serde_json::Value;

use self::usage::History;
use super::parse::{
    BadLine, Body, Entry, Prompt, Request, Tokens, ToolResult, UNKNOWN, clean_name, text_chars,
};
use super::quota::Quota;
use super::time::parse_utc_ms;

/// Second part of the key of a request that comes from a `token_count` event.
const COUNT_KEY: &str = "token_count";

#[derive(Deserialize)]
struct RawLine {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    payload: Option<Value>,
}

/// The data of the first `session_meta` line of a file.
#[derive(Debug)]
struct Meta {
    thread: Option<String>,
    cwd: Option<String>,
    subagent: bool,
}

/// The state of one log file.
#[derive(Debug, Default)]
pub(super) struct CodexFile {
    meta: Option<Meta>,
    /// Model of the latest `turn_context` line.
    model: Option<String>,
    /// Working directory of the latest `turn_context` line.
    cwd: Option<String>,
    history: History,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

impl CodexFile {
    /// Reads the next line of the file. `None` is a line that the meter does not count.
    pub(super) fn parse_line(&mut self, line: &[u8]) -> Result<Option<Entry>, BadLine> {
        // The parse error can quote the content of the line, so the meter drops it.
        let Ok(raw) = serde_json::from_slice::<RawLine>(line) else {
            return Err(BadLine);
        };
        let payload = raw.payload.unwrap_or_default();
        let body = match raw.kind.as_deref() {
            Some("session_meta") => {
                self.set_meta(&payload);
                None
            }
            Some("turn_context") => {
                self.set_turn(&payload);
                None
            }
            Some("token_usage_record") => self.record(&payload)?,
            Some("event_msg") => self.event(&payload),
            Some("response_item") => response_item(&payload),
            _ => None,
        };
        let Some(body) = body else {
            return Ok(None);
        };
        let Some(ts_ms) = raw.timestamp.as_deref().and_then(parse_utc_ms) else {
            return Err(BadLine);
        };
        let meta_cwd = || self.meta.as_ref().and_then(|m| m.cwd.as_ref());
        Ok(Some(Entry {
            ts_ms,
            session: self.session(),
            cwd: self.cwd.as_ref().or_else(meta_cwd).cloned(),
            body,
            items: Vec::new(),
            listing: Vec::new(),
        }))
    }

    /// Only the first meta gives the identity: a fork can hold a copy of the meta of its parent.
    fn set_meta(&mut self, payload: &Value) {
        if self.meta.is_some() {
            return;
        }
        let source = payload.get("source").and_then(Value::as_object);
        self.meta = Some(Meta {
            thread: text(payload, "id").map(|id| clean_name(Some(id))),
            cwd: text(payload, "cwd").map(str::to_owned),
            subagent: source
                .is_some_and(|s| s.contains_key("subagent") || s.contains_key("internal")),
        });
    }

    fn set_turn(&mut self, payload: &Value) {
        if let Some(model) = text(payload, "model") {
            self.model = Some(clean_name(Some(model)));
        }
        if let Some(cwd) = text(payload, "cwd") {
            self.cwd = Some(cwd.to_owned());
        }
    }

    fn session(&self) -> String {
        let thread = self.meta.as_ref().and_then(|m| m.thread.as_deref());
        thread.unwrap_or(UNKNOWN).to_owned()
    }

    fn subagent(&self) -> bool {
        self.meta.as_ref().is_some_and(|m| m.subagent)
    }

    fn request(&self, tokens: Tokens) -> Request {
        Request {
            ts_ms: 0,
            recorded_cost: None,
            session: self.session(),
            model: self.model.as_deref().unwrap_or(UNKNOWN).to_owned(),
            seller: None,
            subagent: self.subagent(),
            tokens,
            other_speed: false,
            many_iterations: false,
            effort: None,
        }
    }

    /// A `token_usage_record` line: one request.
    fn record(&mut self, payload: &Value) -> Result<Option<Body>, BadLine> {
        self.history.saw_record();
        let own = self.meta.as_ref().and_then(|m| m.thread.as_deref());
        let other = text(payload, "thread_id").map(|id| clean_name(Some(id)));
        // A record of a different thread is a copy from a parent.
        if own.zip(other.as_deref()).is_some_and(|(a, b)| a != b) {
            return Ok(None);
        }
        let id = text(payload, "response_id").filter(|id| !id.is_empty());
        let tokens = payload.get("usage").and_then(usage::tokens);
        let (Some(id), Some(tokens)) = (id, tokens) else {
            return Err(BadLine);
        };
        let key = (id.to_owned(), String::new());
        Ok(Some(Body::Usage {
            request: Some((key, self.request(tokens))),
            quota: None,
        }))
    }

    /// An `event_msg` line: token counts, the quota, or a user prompt.
    fn event(&mut self, payload: &Value) -> Option<Body> {
        let prompt = match text(payload, "type")? {
            "token_count" => return self.token_count(payload),
            "user_message" => true,
            "item_completed" => {
                payload.get("item").and_then(|i| text(i, "type")) == Some("UserMessage")
            }
            _ => false,
        };
        (prompt && !self.subagent()).then(|| Body::User {
            prompt: Some(Prompt(None)),
            results: Vec::new(),
        })
    }

    fn token_count(&mut self, payload: &Value) -> Option<Body> {
        let counted = payload.get("info").and_then(|i| self.history.count(i));
        let request =
            counted.map(|(key, tokens)| ((key, COUNT_KEY.to_owned()), self.request(tokens)));
        let quota = payload.get("rate_limits").and_then(Quota::parse);
        (request.is_some() || quota.is_some()).then_some(Body::Usage { request, quota })
    }
}

/// A `response_item` line: a tool call or the output of one.
fn response_item(payload: &Value) -> Option<Body> {
    let kind = text(payload, "type")?;
    let id = || text(payload, "call_id").map(str::to_owned);
    let name = match kind {
        "function_call" | "custom_tool_call" => text(payload, "name"),
        "local_shell_call" => Some("local_shell"),
        "function_call_output" | "custom_tool_call_output" => {
            // The log does not record whether the call failed.
            let result = ToolResult {
                is_error: false,
                chars: text_chars(payload.get("output")),
                ..ToolResult::default()
            };
            return Some(Body::User {
                prompt: None,
                results: vec![(id()?, result)],
            });
        }
        _ => return None,
    };
    Some(Body::Assistant {
        request: None,
        tool_uses: vec![(id()?, clean_name(name), None)],
    })
}
