//! `GET /api/summary`: the meter report as JSON.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::rejection::QueryRejection;
use axum::extract::{self, Query};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::meter::{self, Source};
use crate::serve::error_response;

const DEFAULT_DAYS: u32 = 30;
const MAX_DAYS: u32 = 3650;
const MAX_PROJECT_CHARS: usize = 200;
/// The server gives the same report for this time and does not read the logs again.
const CACHE_TTL: Duration = Duration::from_secs(30);

/// The query as the browser sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawFilter {
    days: Option<u32>,
    project: Option<String>,
}

/// A query inside the limits.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Filter {
    days: u32,
    project: Option<String>,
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
        Ok(Self { days, project })
    }
}

/// The last report.
struct Cached {
    filter: Filter,
    at: Instant,
    json: Bytes,
}

/// State of the API. The lock lets only one scan of the logs run at a time.
#[derive(Clone)]
pub(super) struct State {
    source: Arc<Source>,
    last: Arc<Mutex<Option<Cached>>>,
}

impl State {
    pub(super) fn new(source: Source) -> Self {
        Self {
            source: Arc::new(source),
            last: Arc::default(),
        }
    }
}

/// Replies with the meter report for the query.
pub(super) async fn summary(
    extract::State(state): extract::State<State>,
    query: Result<Query<RawFilter>, QueryRejection>,
) -> Response {
    let Ok(Query(raw)) = query else {
        return bad_request("the query is not correct: use days and project only");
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
    let source = state.source;
    let scan = tokio::task::spawn_blocking(move || -> anyhow::Result<Bytes> {
        let report = source.report(filter.days, filter.project.clone())?;
        let json = Bytes::from(meter::to_json(&report)?);
        *last = Some(Cached {
            filter,
            at: Instant::now(),
            json: json.clone(),
        });
        Ok(json)
    });
    match scan.await {
        Ok(Ok(json)) => json_response(json),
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
