//! The sender of the usage report. It is inert while `ENDPOINT` is `None`: no request is built.
//!
//! One report for each ISO week at most, one attempt for each start, no retry. The transport is
//! injected, so tests need no network.

use std::future::Future;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::week::iso_week;
use super::{Payload, effective_enabled};
use crate::settings::{Settings, replace_file};

mod http;

#[cfg(test)]
mod tests;

pub use http::HttpTransport;

/// The file in the data directory that holds the last week that was sent.
pub const LAST_FILE: &str = "telemetry-last.json";
/// The largest body that Beaver sends, in bytes.
pub const MAX_BODY_BYTES: usize = 8 * 1024;
/// The `content-type` header of the request.
const CONTENT_TYPE: &str = "application/json";

/// The exact `user-agent` header: the name and the version only. It has no system and no host.
pub fn user_agent() -> String {
    format!("beaver/{}", env!("CARGO_PKG_VERSION"))
}

/// The body of the report: the payload in compact JSON. `telemetry show` prints the same payload
/// with indents.
pub fn body(payload: &Payload) -> Option<String> {
    serde_json::to_string(payload).ok()
}

/// A request that the transport sends with the method POST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request<'a> {
    /// The address of the server.
    pub url: &'a str,
    /// All headers of the request. No other header is set by Beaver.
    pub headers: Vec<(&'static str, String)>,
    /// The JSON body.
    pub body: &'a str,
}

/// A way to send a request. It returns the HTTP status, or the kind of the error.
pub trait Transport: Sync {
    /// Sends `request` one time. The error is a fixed word, never a message with a URL.
    fn post(&self, request: &Request<'_>)
    -> impl Future<Output = Result<u16, &'static str>> + Send;
}

/// A report that is ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The ISO week of the report.
    pub week: String,
    /// The body of the report.
    pub body: String,
    /// The file that records the week after a success.
    pub week_file: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LastSent {
    week: String,
}

/// The last week that was sent. A missing or not valid file means never.
fn last_sent(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    // A struct also reads from a JSON array, so the check for an object comes first.
    let value = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    if !value.is_object() {
        return None;
    }
    serde_json::from_value::<LastSent>(value)
        .ok()
        .map(|last| last.week)
}

/// Decides if a report is due, and builds it. It reads small files only, and it calls `build`
/// only when the answer is yes, no variable keeps the report off, and the week is new. `build`
/// gives the body, or `None`.
pub fn prepare(
    settings: &Settings,
    env: &dyn Fn(&str) -> Option<String>,
    data_dir: &Path,
    now_seconds: i64,
    build: impl FnOnce() -> Option<String>,
) -> Option<Plan> {
    if !effective_enabled(settings, env) {
        return None;
    }
    let week = iso_week(now_seconds);
    let week_file = data_dir.join(LAST_FILE);
    if last_sent(&week_file).as_deref() == Some(week.as_str()) {
        return None;
    }
    let body = build()?;
    if body.len() > MAX_BODY_BYTES {
        tracing::warn!(size = body.len(), "the usage report is too large: not sent");
        return None;
    }
    Some(Plan {
        week,
        body,
        week_file,
    })
}

/// Sends the report if one is due. With no `endpoint`, it returns at once and builds nothing.
/// `prepare_plan` runs on a blocking thread. One attempt: a success saves the week, and any other
/// result only logs the status or the kind of the error.
pub async fn send_due<T, P>(endpoint: Option<&str>, prepare_plan: P, transport: &T)
where
    T: Transport,
    P: FnOnce() -> Option<Plan> + Send + 'static,
{
    let Some(url) = endpoint else {
        return;
    };
    let Ok(Some(plan)) = tokio::task::spawn_blocking(prepare_plan).await else {
        return;
    };
    let request = Request {
        url,
        headers: vec![
            ("content-type", CONTENT_TYPE.to_owned()),
            ("user-agent", user_agent()),
        ],
        body: &plan.body,
    };
    match transport.post(&request).await {
        Ok(status) if (200..300).contains(&status) => mark_sent(&plan),
        Ok(status) => tracing::debug!(status, "the usage report was not accepted"),
        Err(kind) => tracing::debug!(kind, "the usage report was not sent"),
    }
}

fn mark_sent(plan: &Plan) {
    let content = LastSent {
        week: plan.week.clone(),
    };
    let Ok(text) = serde_json::to_string(&content) else {
        return;
    };
    if let Err(error) = replace_file(&plan.week_file, text.as_bytes()) {
        tracing::debug!(kind = ?error.kind(), "cannot save the week of the usage report");
    }
}
