//! `GET /api/money`: the numbers of the Money view. The route needs the token of this run.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Json, Query, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::get;
use serde::{Deserialize, Serialize};

use super::manage::{Failure, Shared, blocking, require_token};
use crate::delegate::records_path;
use crate::meter::Source;
use crate::money::{DAY_MS, Report, Saved, Tally, for_each_line};
use crate::paths::default_profile_path;
use crate::price::Prices;

#[cfg(test)]
mod tests;

const DEFAULT_DAYS: u32 = 30;
const MAX_DAYS: u32 = 3650;

#[derive(Clone)]
struct MoneyState {
    manage: Shared,
    source: Arc<Source>,
}

/// The query as the browser sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuery {
    days: Option<u32>,
}

#[derive(Serialize)]
struct Reply {
    #[serde(flatten)]
    report: Report,
    /// The rows of the price table: the choices for the reference model.
    reference_models: Vec<String>,
}

pub(super) fn routes(manage: Shared, source: Arc<Source>) -> Router {
    Router::new()
        .route("/api/money", get(show))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&manage),
            require_token,
        ))
        .with_state(MoneyState { manage, source })
}

fn now_ms() -> Result<u64, Failure> {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| Failure::internal("the clock is before 1970", &e))?;
    u64::try_from(since_epoch.as_millis())
        .map_err(|e| Failure::internal("the clock is not valid", &e))
}

async fn show(
    State(state): State<MoneyState>,
    query: Result<Query<RawQuery>, QueryRejection>,
) -> Result<Json<Reply>, Failure> {
    let bad = |message| Failure::new(StatusCode::BAD_REQUEST, message);
    let Ok(Query(raw)) = query else {
        return Err(bad("the query is not correct: use days only"));
    };
    let days = raw.days.unwrap_or(DEFAULT_DAYS);
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(bad("days must be from 1 to 3650"));
    }
    let now = now_ms()?;
    blocking(move || compute(&state, days, now).map(Json)).await
}

/// Reads the settings and the files. A file that cannot be read is an error with no detail.
fn compute(state: &MoneyState, days: u32, now_ms: u64) -> Result<Reply, Failure> {
    let settings = state.manage.settings()?;
    let data = state.manage.machine.data_dir.as_deref();
    let prices = data.map_or_else(Prices::default, Prices::load);
    let since_ms = now_ms.saturating_sub(u64::from(days) * DAY_MS);
    let reference = settings.money.reference_model.clone();
    let mut tally = Tally::new(since_ms, &prices, reference.as_deref());
    let unreadable =
        |e: std::io::Error| Failure::internal("cannot read the money files", &e.kind());
    if let Some(data) = data {
        for_each_line(&default_profile_path(data), |line| {
            tally.add_profile_line(line);
        })
        .map_err(unreadable)?;
        for_each_line(&records_path(data), |line| {
            tally.add_delegation_line(line);
        })
        .map_err(unreadable)?;
    }
    // The logs of the agent can be missing: the list value is then unknown.
    let summary = state
        .source
        .report(days, None)
        .inspect_err(|e| tracing::warn!(error = %e.kind(), "cannot read the session logs"))
        .ok();
    let logs = summary.as_ref().map(|summary| summary.list_value());
    let mut report = tally.finish(days, logs, reference, settings.money.monthly_fee_usd);
    let shadow = summary
        .as_ref()
        .and_then(|summary| summary.shadow_difference());
    let mut row = Saved::subagent_shadow(shadow);
    if let Some(hint) = summary.as_ref().and_then(|summary| summary.shadow_hint()) {
        row.note = format!("{} {hint}", row.note);
    }
    report.saved.push(row);
    let reference_models = prices.names().map(str::to_owned).collect();
    Ok(Reply {
        report,
        reference_models,
    })
}
