//! One line of a GitHub Copilot CLI log to the data that the meter counts. Content text is
//! measured, never kept.
//!
//! NOTE: The reader comes from public descriptions of the format. It is not checked on real logs.

mod events;
mod usage;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use self::events::{is_subagent, tool_complete, tool_start, user};
use super::parse::{BadLine, Body, Entry, Request, Tokens, UNKNOWN, clean_name};
use super::time::parse_utc_ms;

/// The name of a session log.
const LOG_NAME: &[u8] = b"events.jsonl";
/// The directory that holds one directory for each session.
const SESSIONS_DIR: &str = "session-state";
/// First part of the key of a request from a shutdown event.
const SHUTDOWN_KEY: &str = "shutdown";
/// Most shutdown requests that one file keeps until its end.
const MAX_SHUTDOWN_REQUESTS: usize = 4096;

/// True if a file with this name can be a session log.
pub(super) fn is_log(name: &[u8]) -> bool {
    name == LOG_NAME
}

/// The session logs of the files: only `session-state/<session>/events.jsonl`. A file with the
/// same name in a different directory, for example in `files` of a session, is no session log.
pub(super) fn session_logs(files: Vec<PathBuf>) -> Vec<PathBuf> {
    let in_session_dir = |path: &Path| {
        let sessions = path.parent().and_then(Path::parent);
        sessions
            .and_then(Path::file_name)
            .is_some_and(|name| name == SESSIONS_DIR)
    };
    files.into_iter().filter(|p| in_session_dir(p)).collect()
}

#[derive(Deserialize)]
struct RawLine {
    #[serde(rename = "type")]
    kind: Option<String>,
    data: Option<Value>,
    id: Option<String>,
    timestamp: Option<String>,
}

/// A request of a usage record that waits for the model of the next assistant message.
#[derive(Debug)]
struct Pending {
    key: String,
    ts_ms: u64,
    tokens: Tokens,
    model: Option<String>,
    subagent: bool,
}

/// The state of one log file. One file holds one session.
#[derive(Debug, Default)]
pub(super) struct CopilotFile {
    session: Option<String>,
    cwd: Option<String>,
    /// The model of the session start or of the latest model change.
    model: Option<String>,
    pending: Option<Pending>,
    /// The file has usage records, so its shutdown events give no requests.
    has_records: bool,
    /// The requests of the shutdown events. They count at the end of a file with no usage record.
    shutdowns: Vec<Entry>,
    /// Entries for the collector, after the entry of the current line.
    queue: VecDeque<Entry>,
}

pub(super) fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

impl CopilotFile {
    /// Reads the next line of the file. `None` is a line that the meter does not count.
    pub(super) fn parse_line(&mut self, line: &[u8]) -> Result<Option<Entry>, BadLine> {
        // The parse error can quote the content of the line, so the meter drops it.
        let Ok(raw) = serde_json::from_slice::<RawLine>(line) else {
            return Err(BadLine);
        };
        let data = raw.data.unwrap_or_default();
        let kind = raw.kind.as_deref().unwrap_or_default();
        match kind {
            "session.start" => {
                self.start(&data);
                return Ok(None);
            }
            "session.model_change" => {
                let model = text(&data, "newModel").or_else(|| text(&data, "model"));
                if let Some(model) = model {
                    self.model = Some(clean_name(Some(model)));
                }
                return Ok(None);
            }
            "session.usage_record"
            | "session.shutdown"
            | "assistant.message"
            | "user.message"
            | "tool.execution_start"
            | "tool.execution_complete" => {}
            _ => return Ok(None),
        }
        let ts_ms = raw.timestamp.as_deref().and_then(parse_utc_ms);
        let Some(ts_ms) = ts_ms else {
            return Err(BadLine);
        };
        let line_id = raw.id.as_deref().filter(|id| !id.is_empty());
        let body = match kind {
            "session.usage_record" => self.record(&data, line_id, ts_ms)?,
            "session.shutdown" => self.shutdown(&data, line_id, ts_ms),
            "assistant.message" => self.assistant(&data),
            "user.message" => user(&data),
            "tool.execution_start" => tool_start(&data),
            _ => tool_complete(&data),
        };
        Ok(body.map(|body| self.entry(ts_ms, body)))
    }

    /// The next entry that the parser kept back.
    pub(super) fn take_queued(&mut self) -> Option<Entry> {
        self.queue.pop_front()
    }

    /// Gives the waiting request, and the shutdown requests of a file with no usage record.
    pub(super) fn end_file(&mut self) {
        self.flush_pending();
        let shutdowns = std::mem::take(&mut self.shutdowns);
        if !self.has_records {
            self.queue.extend(shutdowns);
        }
    }

    /// Only the first start gives the identity. A resumed session keeps it.
    fn start(&mut self, data: &Value) {
        if self.session.is_none() {
            self.session = Some(clean_name(text(data, "sessionId")));
            let context = data.get("context").unwrap_or(&Value::Null);
            self.cwd = text(context, "cwd").map(str::to_owned);
        }
        if let Some(model) = text(data, "selectedModel") {
            self.model = Some(clean_name(Some(model)));
        }
    }

    fn entry(&self, ts_ms: u64, body: Body) -> Entry {
        Entry {
            ts_ms,
            session: self.session_name(),
            cwd: self.cwd.clone(),
            body,
            items: Vec::new(),
            listing: Vec::new(),
        }
    }

    fn session_name(&self) -> String {
        self.session.as_deref().unwrap_or(UNKNOWN).to_owned()
    }

    fn request(&self, model: &str, subagent: bool, tokens: Tokens) -> Request {
        Request {
            ts_ms: 0,
            recorded_cost: None,
            session: self.session_name(),
            model: model.to_owned(),
            seller: None,
            subagent,
            tokens,
            other_speed: false,
            many_iterations: false,
            effort: None,
        }
    }

    /// A usage record: one request. It waits for its model if the record names none.
    fn record(
        &mut self,
        data: &Value,
        line_id: Option<&str>,
        ts_ms: u64,
    ) -> Result<Option<Body>, BadLine> {
        self.has_records = true;
        self.shutdowns.clear();
        let usage = usage::usage_of(data);
        let call = text(usage, "apiCallId").or_else(|| text(data, "apiCallId"));
        let key = call
            .filter(|id| !id.is_empty())
            .or(line_id)
            .ok_or(BadLine)?;
        let model = text(data, "model").or_else(|| text(usage, "model"));
        self.flush_pending();
        self.pending = Some(Pending {
            key: key.to_owned(),
            ts_ms,
            tokens: usage::tokens(usage),
            model: model.map(|m| clean_name(Some(m))),
            subagent: is_subagent(data),
        });
        if model.is_some() {
            self.flush_pending();
        }
        Ok(None)
    }

    /// Queues the waiting request. Without a model of its own, it uses the session model.
    fn flush_pending(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let model = pending.model.as_deref().or(self.model.as_deref());
        let request = self.request(model.unwrap_or(UNKNOWN), pending.subagent, pending.tokens);
        let body = Body::Usage {
            request: Some(((pending.key, String::new()), request)),
            quota: None,
        };
        let entry = self.entry(pending.ts_ms, body);
        self.queue.push_back(entry);
    }

    /// A shutdown event: one request for each model, kept until the end of the file.
    fn shutdown(&mut self, data: &Value, line_id: Option<&str>, ts_ms: u64) -> Option<Body> {
        if self.has_records {
            return None;
        }
        let event = line_id.map_or_else(|| ts_ms.to_string(), str::to_owned);
        for (model, tokens) in usage::shutdown_models(data) {
            if self.shutdowns.len() >= MAX_SHUTDOWN_REQUESTS {
                break;
            }
            let model = clean_name(Some(model));
            let key = (format!("{SHUTDOWN_KEY}\n{event}"), model.clone());
            let body = Body::Usage {
                request: Some((key, self.request(&model, false, tokens))),
                quota: None,
            };
            let entry = self.entry(ts_ms, body);
            self.shutdowns.push(entry);
        }
        None
    }

    /// An assistant message: the model of the waiting request, and the tool calls.
    fn assistant(&mut self, data: &Value) -> Option<Body> {
        if let Some(pending) = self.pending.as_mut() {
            if pending.model.is_none() {
                pending.model = text(data, "model").map(|m| clean_name(Some(m)));
            }
            pending.subagent |= is_subagent(data);
            self.flush_pending();
        }
        let requests = data.get("toolRequests").and_then(Value::as_array);
        let tool_uses: Vec<_> = requests
            .into_iter()
            .flatten()
            .filter_map(|call| {
                let id = text(call, "toolCallId")?;
                Some((id.to_owned(), clean_name(text(call, "name")), None))
            })
            .collect();
        (!tool_uses.is_empty()).then_some(Body::Assistant {
            request: None,
            tool_uses,
        })
    }
}
