//! One line of a Command Code log to the data that the meter counts. Content text is measured,
//! never kept.

use serde_json::Value;

use super::parse::{
    BadLine, Body, Entry, Prompt, Request, Tokens, UNKNOWN, clean_name, is_prompt, recorded_cost,
    tool_results, tool_uses,
};
use super::time::parse_utc_ms;

#[cfg(test)]
mod tests;

/// Message sources that do not come from the user. A source that starts with `mod:` is also one.
const OTHER_SOURCES: [&str; 5] = ["tool", "final_turn", "stop_hook", "branch-summary", "model"];

/// True if a file with this name is a session log.
pub(super) fn is_log(name: &[u8]) -> bool {
    name.ends_with(b".jsonl")
        && !name.ends_with(b".checkpoints.jsonl")
        && !name.ends_with(b".prompts.jsonl")
}

/// The data of the header line of a file.
#[derive(Debug)]
struct Header {
    session: String,
    cwd: Option<String>,
}

/// The state of one log file.
#[derive(Debug, Default)]
pub(super) struct CommandCodeFile {
    header: Option<Header>,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

impl CommandCodeFile {
    /// Reads the next line of the file. `None` is a line that the meter does not count.
    pub(super) fn parse_line(&mut self, line: &[u8]) -> Result<Option<Entry>, BadLine> {
        // The parse error can quote the content of the line, so the meter drops it.
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return Err(BadLine);
        };
        match text(&line, "type") {
            Some("session") => {
                self.header.get_or_insert_with(|| Header {
                    session: clean_name(text(&line, "id")),
                    cwd: text(&line, "cwd").map(str::to_owned),
                });
                Ok(None)
            }
            Some("message") => self.message(&line).map(Some),
            _ => Ok(None),
        }
    }

    fn message(&self, line: &Value) -> Result<Entry, BadLine> {
        let time = text(line, "timestamp").ok_or(BadLine)?;
        let ts_ms = parse_utc_ms(time).ok_or(BadLine)?;
        let header = self.header.as_ref();
        let session = header.map_or(UNKNOWN, |h| h.session.as_str()).to_owned();
        // A fork or a clone copies a line without a change, so this key finds the copy.
        let key = text(line, "id").map(|id| (id.to_owned(), time.to_owned()));
        let empty = Value::Null;
        let message = line.get("message").unwrap_or(&empty);
        let role = text(message, "role");
        let body = if role == Some("assistant") {
            Body::Assistant {
                request: key.and_then(|key| Some((key, request(line, &session)?))),
                tool_uses: tool_uses(message),
            }
        } else {
            let content = message.get("content");
            let prompt = role == Some("user") && is_prompt(content) && from_user(message);
            Body::User {
                prompt: prompt.then(|| Prompt(key.map(|(id, time)| format!("{id}\n{time}")))),
                results: tool_results(content),
            }
        };
        Ok(Entry {
            ts_ms,
            session,
            cwd: header.and_then(|h| h.cwd.clone()),
            body,
            items: Vec::new(),
            listing: Vec::new(),
        })
    }
}

/// True if the meta data of the message does not show a different author than the user.
fn from_user(message: &Value) -> bool {
    let Some(meta) = message.get("meta") else {
        return true;
    };
    let flagged = ["isMeta", "isSummary", "isAutomated"]
        .iter()
        .any(|key| meta.get(key).and_then(Value::as_bool) == Some(true));
    let other =
        text(meta, "source").is_some_and(|s| OTHER_SOURCES.contains(&s) || s.starts_with("mod:"));
    !flagged && !other
}

/// The request of an assistant line that has usage.
fn request(line: &Value, session: &str) -> Option<Request> {
    let usage = line.get("usage").filter(|u| u.is_object())?;
    let count = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    let (read, write) = (count("cacheReadTokens"), count("cacheWriteTokens"));
    let long_write = count("cacheWriteTokens1h").min(write);
    // The input includes the cache read and the cache write tokens.
    let new = count("inputTokens")
        .saturating_sub(read)
        .saturating_sub(write);
    Some(Request {
        ts_ms: 0,
        recorded_cost: recorded_cost(usage.get("costUsd")),
        session: session.to_owned(),
        model: clean_name(text(line, "model")),
        seller: None,
        subagent: false,
        tokens: Tokens([
            new,
            write - long_write,
            long_write,
            read,
            count("outputTokens"),
        ]),
        other_speed: false,
        many_iterations: false,
        effort: None,
    })
}
