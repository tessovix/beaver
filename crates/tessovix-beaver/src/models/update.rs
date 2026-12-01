//! Which providers need a new list, and the tries that get it.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::cache::{self, Cache, ModelsError};
use super::{TIMEOUT, Target, fetch};
use crate::providers::{ApiKind, Provider, ProviderError, Route, Snapshot, Store};

/// Time between two looks for a list that is due.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// Why Beaver cannot ask a provider. No message holds a key.
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    /// A problem of the provider file or of the master key.
    #[error(transparent)]
    Providers(#[from] ProviderError),
    /// The provider has no enabled key.
    #[error("the provider has no enabled key")]
    NoKey,
    /// The master key does not open the first enabled key.
    #[error("Beaver cannot read the saved key")]
    Unreadable,
}

fn target(provider: &Provider, store: &Store) -> Result<Target, PlanError> {
    if !provider.keys.iter().any(|key| key.enabled) {
        return Err(PlanError::NoKey);
    }
    let master = store.master()?;
    // The proxy sends `GET /v1/models` as a chat completions request.
    match Snapshot::route_of(provider, ApiKind::Chat, master.as_ref()) {
        Route::Ready(upstream) => Ok(Target {
            provider: provider.id.clone(),
            upstream,
        }),
        _ => Err(PlanError::Unreadable),
    }
}

/// The request for the list of one provider. Blocking.
pub fn plan(store: &Store, provider: &str) -> Result<Target, PlanError> {
    let file = store.read()?.unwrap_or_default();
    let found = file.providers.iter().find(|p| p.id == provider);
    target(found.ok_or(ProviderError::NotFound)?, store)
}

/// The requests for the lists that are due. A provider with no usable key has none. Blocking.
fn plan_due(store: &Store, now_ms: u64, at_start: bool) -> Result<Vec<Target>, PlanError> {
    let file = store.read()?.unwrap_or_default();
    let cache = Cache::read(&store.models_path()).unwrap_or_default();
    let due = file.providers.iter().filter(|p| {
        let list = cache.list(&p.id, &p.base_url);
        list.is_none_or(|list| list.is_due(&p.base_url, now_ms, at_start))
    });
    Ok(due.filter_map(|p| target(p, store).ok()).collect())
}

/// Saves the result of one try. A provider that is gone gets nothing. Blocking.
pub fn save(
    store: &Store,
    target: &Target,
    result: Result<std::collections::BTreeMap<String, super::Model>, super::FetchError>,
    now_ms: u64,
) -> Result<(), ModelsError> {
    let file = store.read().ok().flatten().unwrap_or_default();
    let known = file.providers.into_iter().map(|p| p.id).collect();
    if let Err(error) = &result {
        tracing::warn!(provider = %target.provider, %error, "no model list");
    }
    cache::record(
        &store.models_path(),
        &known,
        &target.provider,
        &target.upstream.base,
        result.map_err(|e| e.to_string()),
        now_ms,
    )
}

/// Gets each list that is due, one after the other. `at_start`: see
/// [`super::ModelList::is_due`].
pub async fn update_due(store: &Arc<Store>, proxy_port: u16, now_ms: u64, at_start: bool) {
    let files = Arc::clone(store);
    let planned = tokio::task::spawn_blocking(move || plan_due(&files, now_ms, at_start)).await;
    let targets = match planned {
        Ok(Ok(targets)) => targets,
        Ok(Err(error)) => {
            tracing::debug!(%error, "no model list update");
            return;
        }
        Err(error) => {
            tracing::warn!(%error, "the read of the providers stopped");
            return;
        }
    };
    for target in targets {
        let result = fetch(&target, &[proxy_port], TIMEOUT).await;
        let files = Arc::clone(store);
        let saved =
            tokio::task::spawn_blocking(move || save(&files, &target, result, now_ms)).await;
        if let Ok(Err(error)) = saved {
            tracing::warn!(%error, "cannot save a model list");
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Keeps the lists new while the program runs. `proxy_port` is the port of this proxy. Call it
/// in a Tokio runtime.
pub fn spawn_updates(store: Store, proxy_port: u16) {
    let store = Arc::new(store);
    tokio::spawn(async move {
        let mut at_start = true;
        loop {
            update_due(&store, proxy_port, now_ms(), at_start).await;
            at_start = false;
            tokio::time::sleep(LOOK_EVERY).await;
        }
    });
}
