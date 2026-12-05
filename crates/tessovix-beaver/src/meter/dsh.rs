//! One line of a DeepSeek Harness log to the data that the meter counts, and the choice of the
//! log files. Content text is measured, never kept.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::parse::{
    BadLine, Body, Entry, Prompt, Request, Tokens, ToolResult, UNKNOWN, clean_name, text_chars,
};
use crate::price::Seller;

#[cfg(test)]
mod tests;

/// First part of the key of a compaction request. A message key has an empty second part, so the
/// two kinds cannot be equal.
const COMPACTION_KEY: &str = "compaction";

/// The version of a session log with this file name. `None`: not a session log.
pub(super) fn version(name: &[u8]) -> Option<u64> {
    let name = std::str::from_utf8(name).ok()?;
    let name = name.strip_suffix(".zstd").unwrap_or(name);
    let middle = name.strip_prefix("session")?.strip_suffix(".jsonl")?;
    if middle.is_empty() {
        return Some(0);
    }
    let digits = middle.strip_prefix(".v")?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The session log with the highest version of each directory: it holds the full history. If a
/// version has a plain and a compressed file, the plain one wins.
pub(super) fn newest(files: Vec<PathBuf>) -> Vec<PathBuf> {
    let rank = |path: &Path| {
        let name = path.file_name()?.as_encoded_bytes();
        Some((version(name)?, !name.ends_with(b".zstd")))
    };
    let mut best: BTreeMap<PathBuf, ((u64, bool), PathBuf)> = BTreeMap::new();
    for path in files {
        let (Some(rank), Some(dir)) = (rank(&path), path.parent()) else {
            continue;
        };
        let dir = dir.to_owned();
        if best.get(&dir).is_none_or(|(old, _)| rank > *old) {
            best.insert(dir, (rank, path));
        }
    }
    best.into_values().map(|(_, path)| path).collect()
}

/// The data of the header line of a file.
#[derive(Debug)]
struct Header {
    session: String,
    cwd: Option<String>,
    subagent: bool,
}

/// The state of one log file.
#[derive(Debug, Default)]
pub(super) struct DshFile {
    header: Option<Header>,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

impl Header {
    fn read(line: &Value) -> Self {
        let depth = line.get("delegationDepth").and_then(Value::as_u64);
        Self {
            session: clean_name(text(line, "id")),
            cwd: text(line, "cwd").map(str::to_owned),
            subagent: text(line, "origin") == Some("subagent") || depth.is_some_and(|d| d > 0),
        }
    }
}

impl DshFile {
    /// Reads the next line of the file. `None` is a line that the meter does not count.
    pub(super) fn parse_line(&mut self, line: &[u8]) -> Result<Option<Entry>, BadLine> {
        // The parse error can quote the content of the line, so the meter drops it.
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return Err(BadLine);
        };
        let kind = text(&line, "type").unwrap_or_default();
        if kind == "session" {
            self.header.get_or_insert_with(|| Header::read(&line));
            return Ok(None);
        }
        let empty = Value::Null;
        let data = line.get("data").unwrap_or(&empty);
        let body = match kind {
            "assistant/message" => self.reply(data),
            "compaction/summary" => self.compaction(&line, data)?,
            "user/message" => self.prompt(data),
            "tool/call" => call(data),
            "tool/result" => result(data),
            _ => None,
        };
        let Some(body) = body else {
            return Ok(None);
        };
        let ts_ms = line.get("time").and_then(Value::as_u64).ok_or(BadLine)?;
        Ok(Some(Entry {
            ts_ms,
            session: self.session(),
            cwd: self.header.as_ref().and_then(|h| h.cwd.clone()),
            body,
            items: Vec::new(),
            listing: Vec::new(),
        }))
    }

    fn session(&self) -> String {
        let header = self.header.as_ref();
        header.map_or(UNKNOWN, |h| h.session.as_str()).to_owned()
    }

    fn subagent(&self) -> bool {
        self.header.as_ref().is_some_and(|h| h.subagent)
    }

    /// `origin` holds the `model` and the `provider` of the request.
    fn request(&self, origin: &Value, usage: &Value) -> Option<Request> {
        usage.as_object()?;
        let count = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
        Some(Request {
            ts_ms: 0,
            recorded_cost: None,
            session: self.session(),
            model: clean_name(text(origin, "model")),
            seller: text(origin, "provider").and_then(Seller::from_id),
            subagent: self.subagent(),
            // The input excludes the cache. The output includes the reasoning tokens.
            tokens: Tokens([
                count("inputTokens"),
                count("cacheWriteTokens"),
                0,
                count("cacheReadTokens"),
                count("outputTokens"),
            ]),
            other_speed: false,
            many_iterations: false,
            effort: None,
        })
    }

    /// An assistant message with usage: one request.
    fn reply(&self, data: &Value) -> Option<Body> {
        let message = data.get("message")?;
        let id = text(message, "id")?;
        let source = message.get("source").unwrap_or(&Value::Null);
        let request = self.request(source, data.get("usage")?)?;
        Some(Body::Assistant {
            request: Some(((id.to_owned(), String::new()), request)),
            tool_uses: Vec::new(),
        })
    }

    /// A compaction with usage: one request. A fork copies the time and the sequence number.
    fn compaction(&self, line: &Value, data: &Value) -> Result<Option<Body>, BadLine> {
        let Some(request) = data.get("usage").and_then(|u| self.request(data, u)) else {
            return Ok(None);
        };
        let number = |key: &str| line.get(key).and_then(Value::as_u64).ok_or(BadLine);
        let place = format!("{}/{}", number("time")?, number("seq")?);
        Ok(Some(Body::Assistant {
            request: Some(((COMPACTION_KEY.to_owned(), place), request)),
            tool_uses: Vec::new(),
        }))
    }

    /// A message of the user. A subagent has none: its messages come from an agent.
    fn prompt(&self, data: &Value) -> Option<Body> {
        let kind = data.get("source").and_then(|s| text(s, "kind"));
        (kind == Some("user") && !self.subagent()).then(|| Body::User {
            prompt: Some(Prompt(text(data, "id").map(str::to_owned))),
            results: Vec::new(),
        })
    }
}

fn call(data: &Value) -> Option<Body> {
    let id = text(data, "callId")?.to_owned();
    Some(Body::Assistant {
        request: None,
        tool_uses: vec![(id, clean_name(text(data, "name")), None)],
    })
}

fn result(data: &Value) -> Option<Body> {
    let message = data.get("message")?;
    let id = text(message, "toolCallId")?.to_owned();
    let result = ToolResult {
        is_error: message.get("isError").and_then(Value::as_bool) == Some(true),
        chars: text_chars(message.get("content")),
        ..ToolResult::default()
    };
    Some(Body::User {
        prompt: None,
        results: vec![(id, result)],
    })
}
