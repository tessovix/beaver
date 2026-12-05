//! `GET /api/summary`: the meter report as JSON.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::rejection::QueryRejection;
use axum::extract::{self, Query};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use clap::ValueEnum as _;
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::meter::{self, LogFormat, Source};
use crate::paths::data_dir;
use crate::serve::error_response;

#[cfg(test)]
mod tests;

const DEFAULT_DAYS: u32 = 30;
const MAX_DAYS: u32 = 3650;
const MAX_PROJECT_CHARS: usize = 200;
/// The server gives the same report for this time and does not read the logs again.
const CACHE_TTL: Duration = Duration::from_secs(30);
const BAD_AGENT: &str =
    "agent must be claude-code, codex, opencode, deepseek-harness, command-code or copilot-cli";
const NO_LOGS: &str = "No logs of this agent on this machine.";

/// The query as the browser sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawFilter {
    days: Option<u32>,
    project: Option<String>,
    agent: Option<String>,
}

/// A query inside the limits. It is also the key of the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Filter {
    days: u32,
    project: Option<String>,
    agent: LogFormat,
}

impl TryFrom<RawFilter> for Filter {
    type Error = &'static str;

    fn try_from(raw: RawFilter) -> Result<Self, Self::Error> {
        let days = raw.days.unwrap_or(DEFAULT_DAYS);
        if !(1..=MAX_DAYS).contains(&days) {
            return Err("days must be from 1 to 3650");
        }
        let project = raw.project.filter(|text| !text.is_empty());
        if project
            .as_ref()
            .is_some_and(|text| text.chars().count() > MAX_PROJECT_CHARS)
        {
            return Err("project must have 200 characters or less");
        }
        let agent = raw
            .agent
            .as_deref()
            .map_or(Ok(LogFormat::ClaudeCode), parse_agent)?;
        Ok(Self {
            days,
            project,
            agent,
        })
    }
}

/// The agent with this command line name. An alias, such as `dsh`, is not valid.
fn parse_agent(name: &str) -> Result<LogFormat, &'static str> {
    LogFormat::value_variants()
        .iter()
        .copied()
        .find(|format| {
            format
                .to_possible_value()
                .is_some_and(|value| value.get_name() == name)
        })
        .ok_or(BAD_AGENT)
}

/// Finds the log locations of an agent.
type Locate = dyn Fn(LogFormat) -> Vec<PathBuf> + Send + Sync;

/// The sources of the agents. Claude Code uses the source of the page. Each other agent gets a
/// new source for each scan, so that the page sees a log location that an install adds.
#[derive(Clone)]
struct Agents {
    claude_code: Arc<Source>,
    locate: Arc<Locate>,
    data: Option<PathBuf>,
    home: Option<PathBuf>,
}

impl Agents {
    /// The source of `agent`. `None` if the agent has no log location.
    fn source(&self, agent: LogFormat) -> Option<Arc<Source>> {
        if agent == LogFormat::ClaudeCode {
            return Some(Arc::clone(&self.claude_code));
        }
        let dirs = (self.locate)(agent);
        if dirs.is_empty() {
            return None;
        }
        let source =
            Source::of_default_locations(agent, dirs, self.data.clone(), self.home.clone());
        Some(Arc::new(source))
    }
}

/// The last report.
struct Cached {
    filter: Filter,
    at: Instant,
    json: Bytes,
}

/// State of the API. The lock lets only one scan of the logs run at a time. The cache holds
/// one report only.
#[derive(Clone)]
pub(super) struct State {
    agents: Agents,
    last: Arc<Mutex<Option<Cached>>>,
}

impl State {
    /// The state with `source` for Claude Code and the default log locations of the other agents.
    pub(super) fn new(source: Arc<Source>) -> Self {
        Self::with_locate(
            source,
            Arc::new(LogFormat::default_dirs),
            data_dir(),
            meter::home_dir(),
        )
    }

    fn with_locate(
        claude_code: Arc<Source>,
        locate: Arc<Locate>,
        data: Option<PathBuf>,
        home: Option<PathBuf>,
    ) -> Self {
        let agents = Agents {
            claude_code,
            locate,
            data,
            home,
        };
        Self {
            agents,
            last: Arc::default(),
        }
    }
}

/// The result of a scan.
enum Scan {
    Report(Bytes),
    NoLogs,
}

/// Replies with the meter report for the query.
pub(super) async fn summary(
    extract::State(state): extract::State<State>,
    query: Result<Query<RawFilter>, QueryRejection>,
) -> Response {
    let Ok(Query(raw)) = query else {
        return bad_request("the query is not correct: use days, project and agent only");
    };
    let filter = match Filter::try_from(raw) {
        Ok(filter) => filter,
        Err(message) => return bad_request(message),
    };
    // The blocking task owns the lock. A client that leaves does not start a second scan.
    let mut last = state.last.lock_owned().await;
    if let Some(cached) = last
        .as_ref()
        .filter(|c| c.filter == filter && c.at.elapsed() < CACHE_TTL)
    {
        return json_response(cached.json.clone());
    }
    let agents = state.agents;
    // The search for the log locations reads the disk, so it is also in the blocking task.
    let scan = tokio::task::spawn_blocking(move || -> anyhow::Result<Scan> {
        let Some(source) = agents.source(filter.agent) else {
            return Ok(Scan::NoLogs);
        };
        let report = source.report(filter.days, filter.project.clone())?;
        let json = Bytes::from(meter::to_json(&report)?);
        *last = Some(Cached {
            filter,
            at: Instant::now(),
            json: json.clone(),
        });
        Ok(Scan::Report(json))
    });
    match scan.await {
        Ok(Ok(Scan::Report(json))) => json_response(json),
        Ok(Ok(Scan::NoLogs)) => error_response(StatusCode::NOT_FOUND, NO_LOGS, "not_found_error"),
        Ok(Err(e)) => read_failed(&e),
        Err(e) => read_failed(&e),
    }
}

fn json_response(json: Bytes) -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        Body::from(json),
    )
        .into_response()
}

fn bad_request(message: &str) -> Response {
    error_response(StatusCode::BAD_REQUEST, message, "invalid_request_error")
}

/// Logs the cause. The client gets no detail.
fn read_failed(cause: &dyn std::fmt::Display) -> Response {
    tracing::warn!(error = %cause, "cannot make the meter report");
    error_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        "cannot read the session logs",
        "server_error",
    )
}
