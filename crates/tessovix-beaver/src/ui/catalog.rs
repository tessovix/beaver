//! `/api/catalog`: the suggested providers with free models. A `GET` reads the saved catalog
//! only. A `POST` to `/api/catalog/refresh` can send one request to the catalog service. Each
//! route needs the token of this run.

use std::path::{Path, PathBuf};

use axum::extract::rejection::JsonRejection;
use axum::extract::{Json, State};
use serde::{Deserialize, Serialize};

use super::manage::{Failure, Manage, Shared, accept, blocking};
use super::models::now_ms;
use super::providers::store;
use crate::catalog::{
    Cache, CacheError, ROWS, Suggestion, TIMEOUT, UNCHECKED, claim, fetch, path, record,
    suggestions,
};

#[cfg(test)]
mod tests;

#[derive(Serialize)]
pub(super) struct View {
    /// The version of the saved catalog.
    version: Option<String>,
    /// Why the last try failed, or why Beaver cannot read the file.
    error: Option<String>,
    /// True if there was no try in the last 24 hours.
    due: bool,
    providers: Vec<Suggestion<'static>>,
}

/// The body of a request for a new catalog: an empty object.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Refresh {}

/// The location of the saved catalog.
fn file(state: &Manage) -> Result<PathBuf, Failure> {
    Ok(path(&store(state)?.models_path()))
}

fn failure(error: CacheError) -> Failure {
    Failure::internal(error.to_string(), &format!("{error:?}"))
}

/// The saved catalog. Blocking.
fn view(file: &Path) -> View {
    let cache = Cache::read(file).unwrap_or_else(|e| Cache {
        error: Some(e.to_string()),
        ..Cache::default()
    });
    let due = cache.is_due(now_ms());
    let version = cache.catalog.as_ref().map(|c| c.version.clone());
    let providers = cache.catalog.map(|c| suggestions(c, &ROWS, &UNCHECKED));
    View {
        version,
        error: cache.error,
        due,
        providers: providers.unwrap_or_default(),
    }
}

/// Shows the saved catalog. It does not use the network.
pub(super) async fn show(State(state): State<Shared>) -> Result<Json<View>, Failure> {
    blocking(move || Ok(Json(view(&file(&state)?)))).await
}

/// Sends one request, if the last try is old enough, then replies with the saved catalog. A try
/// that fails is in the reply. No lock is held while Beaver waits for the service.
pub(super) async fn refresh(
    State(state): State<Shared>,
    body: Result<Json<Refresh>, JsonRejection>,
) -> Result<Json<View>, Failure> {
    accept(body)?;
    let files = state.clone();
    let (file, claimed) = blocking(move || {
        let file = file(&files)?;
        let claimed = claim(&file, now_ms()).map_err(failure)?;
        Ok((file, claimed))
    })
    .await?;
    let result = if claimed {
        Some(fetch(&state.machine.catalog.url, TIMEOUT).await)
    } else {
        None
    };
    blocking(move || {
        if let Some(result) = result {
            let key = &state.machine.catalog.key;
            record(&file, result, key, now_ms()).map_err(failure)?;
        }
        Ok(Json(view(&file)))
    })
    .await
}
