//! `/api/providers/models`: gets the model list of one provider, and shows each list.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::rejection::JsonRejection;
use axum::extract::{Json, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::manage::{Failure, Shared, accept, blocking};
use super::providers::{View, store, view};
use crate::models::{Model, ModelList, PlanError, TIMEOUT, fetch, plan, save};

#[cfg(test)]
mod tests;

#[derive(Serialize)]
struct Row {
    id: String,
    #[serde(flatten)]
    model: Model,
}

/// What the page shows of one list.
#[derive(Serialize)]
pub(super) struct ListView {
    /// Time after the last good list. `None`: there is no good list.
    age_seconds: Option<u64>,
    /// True if "free only" does not accept the list.
    stale: bool,
    error: Option<String>,
    free: usize,
    list: Vec<Row>,
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(super) fn list_view(list: &ModelList, now_ms: u64) -> ListView {
    let age = list.fetched_ms.map(|at| now_ms.saturating_sub(at));
    let rows = list.models.iter().map(|(id, model)| Row {
        id: id.clone(),
        model: *model,
    });
    ListView {
        age_seconds: age.map(|age| age / 1000),
        stale: !list.is_fresh(now_ms),
        error: list.error.clone(),
        free: list.models.values().filter(|model| model.free).count(),
        list: rows.collect(),
    }
}

/// The body of a request for a new list.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    provider: String,
}

fn failure(error: PlanError) -> Failure {
    let status = match &error {
        PlanError::Providers(crate::providers::ProviderError::NotFound) => StatusCode::NOT_FOUND,
        PlanError::NoKey => StatusCode::BAD_REQUEST,
        PlanError::Providers(_) | PlanError::Unreadable => StatusCode::CONFLICT,
    };
    Failure::new(status, error.to_string())
}

/// Gets the list of one provider, then replies with the new state. A try that fails is in the
/// state. No lock is held while Beaver waits for the provider.
pub(super) async fn update(
    State(state): State<Shared>,
    body: Result<Json<Update>, JsonRejection>,
) -> Result<Json<View>, Failure> {
    let Update { provider } = accept(body)?;
    let files = state.clone();
    let (target, ports) = blocking(move || {
        let target = plan(store(&files)?, &provider).map_err(failure)?;
        Ok((target, files.proxy_ports()))
    })
    .await?;
    let result = fetch(&target, &ports, TIMEOUT).await;
    blocking(move || {
        save(store(&state)?, &target, result, now_ms())
            .map_err(|e| Failure::internal(e.to_string(), &format!("{e:?}")))?;
        view(&state).map(Json)
    })
    .await
}
