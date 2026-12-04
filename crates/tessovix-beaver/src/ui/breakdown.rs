//! `GET /api/breakdown`: the cost breakdown of the Breakdown view. The route needs the token of
//! this run.

use std::sync::Arc;

use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Json, Query, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::get;
use serde::Deserialize;

use super::manage::{Failure, Shared, blocking, require_token};
use crate::meter::{Breakdown, Source};

#[cfg(test)]
mod tests;

const DEFAULT_DAYS: u32 = 30;
const MAX_DAYS: u32 = 3650;

/// The query as the browser sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuery {
    days: Option<u32>,
}

pub(super) fn routes(manage: Shared, source: Arc<Source>) -> Router {
    Router::new()
        .route("/api/breakdown", get(show))
        .route_layer(middleware::from_fn_with_state(manage, require_token))
        .with_state(source)
}

async fn show(
    State(source): State<Arc<Source>>,
    query: Result<Query<RawQuery>, QueryRejection>,
) -> Result<Json<Breakdown>, Failure> {
    let bad = |message| Failure::new(StatusCode::BAD_REQUEST, message);
    let Ok(Query(raw)) = query else {
        return Err(bad("the query is not correct: use days only"));
    };
    let days = raw.days.unwrap_or(DEFAULT_DAYS);
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(bad("days must be from 1 to 3650"));
    }
    blocking(move || {
        source
            .breakdown(days, None)
            .map(Json)
            .map_err(|e| Failure::internal("cannot read the session logs", &e.kind()))
    })
    .await
}
