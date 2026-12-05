//! `/api/providers`: the saved providers, their keys, and the Beaver key. Each route needs the
//! token of this run. No reply holds a saved key.

use std::collections::BTreeMap;
use std::path::Path;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Json, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::manage::{Failure, Manage, Shared, accept, blocking};
use super::models::{ListView, list_view, now_ms};
use crate::catalog::{Training, by_base_url};
use crate::meter::beaver_plugin_enabled;
use crate::models::Cache;
use crate::providers::{
    Change, MasterKey, MessagesAuth, OffReason, PRESETS, Preset, Provider, ProviderError,
    ProviderFile, Selected, Store, check_master,
};
use crate::serve::{Pause, read_pauses};

#[cfg(test)]
mod tests;

#[derive(Serialize)]
struct KeyView {
    id: String,
    name: String,
    last4: String,
    enabled: bool,
    free_only: bool,
    /// False if the master key does not open this key.
    readable: bool,
    /// Why Beaver turned the key off.
    off_reason: Option<OffReason>,
    /// The pause of the key that did not end.
    paused: Option<Pause>,
}

#[derive(Serialize)]
struct ProviderView {
    id: String,
    name: String,
    base_url: String,
    messages_auth: MessagesAuth,
    delegate: bool,
    rotate: bool,
    /// The training label, if the address is in the table of suggested providers.
    training: Option<Training>,
    keys: Vec<KeyView>,
    /// The model list of this address, after the first try.
    models: Option<ListView>,
}

#[derive(Serialize)]
pub(super) struct View {
    providers: Vec<ProviderView>,
    selected: Selected,
    /// True if a Beaver key exists.
    beaver_key: bool,
    /// A problem of the provider file or of the master key.
    error: Option<String>,
    /// The base address of the proxy. `None` if the settings file is not valid.
    proxy_url: Option<String>,
    /// Location of the provider file.
    path: String,
    presets: &'static [Preset],
    /// True if the Claude Code settings turn on the Beaver plugin.
    plugin_enabled: bool,
}

/// The body of a request for a new Beaver key: an empty object.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewKey {}

/// The one reply that holds a key: the new Beaver key. It has no `Debug`.
#[derive(Serialize)]
pub(super) struct BeaverKey {
    key: String,
}

pub(super) fn store(state: &Manage) -> Result<&Store, Failure> {
    state.machine.providers.as_ref().ok_or_else(|| {
        let message = "Beaver cannot find its config and data directories.";
        Failure::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    })
}

/// The status of each error. The messages of [`ProviderError`] hold no input.
fn failure(error: ProviderError) -> Failure {
    use ProviderError as E;
    let status = match &error {
        E::Name | E::KeyText | E::KeyRefused | E::Address => StatusCode::BAD_REQUEST,
        E::ProviderLimit | E::KeyLimit => StatusCode::BAD_REQUEST,
        E::NotFound => StatusCode::NOT_FOUND,
        E::TooLarge | E::Parse { .. } | E::Invalid(_) => StatusCode::CONFLICT,
        E::MasterVariable | E::MasterMissing | E::MasterWrong | E::MasterFile => {
            StatusCode::CONFLICT
        }
        E::Read(_) | E::Write(_) | E::MasterIo(_) | E::Crypto => {
            return Failure::internal(error.to_string(), &format!("{error:?}"));
        }
    };
    Failure::new(status, error.to_string())
}

fn provider_view(
    provider: &Provider,
    master: Option<&MasterKey>,
    lists: &Cache,
    pauses: &BTreeMap<String, Pause>,
    now_ms: u64,
) -> ProviderView {
    let keys = provider
        .keys
        .iter()
        .map(|key| KeyView {
            id: key.id.clone(),
            name: key.name.clone(),
            last4: key.last4.clone(),
            enabled: key.enabled,
            free_only: key.free_only,
            readable: master.is_some_and(|master| provider.readable(key, master)),
            off_reason: key.off_reason,
            paused: pauses.get(&key.id).filter(|p| p.until_ms > now_ms).copied(),
        })
        .collect();
    ProviderView {
        id: provider.id.clone(),
        name: provider.name.clone(),
        base_url: provider.base_url.clone(),
        messages_auth: provider.messages_auth,
        delegate: provider.delegate,
        rotate: provider.rotate,
        training: by_base_url(&provider.base_url).map(|row| row.training),
        keys,
        models: lists
            .list(&provider.id, &provider.base_url)
            .map(|list| list_view(list, now_ms)),
    }
}

/// True if the settings of Claude Code in the home directory turn on the Beaver plugin.
fn plugin_enabled(state: &Manage) -> bool {
    let machine = &state.machine;
    let name = if machine.windows {
        "USERPROFILE"
    } else {
        "HOME"
    };
    (machine.env)(name).is_some_and(|home| beaver_plugin_enabled(Path::new(&home)))
}

/// The file and the master key on the disk, at the time `now_ms`. Blocking.
pub(super) fn view_at(state: &Manage, now_ms: u64) -> Result<View, Failure> {
    let store = store(state)?;
    let (file, read_error) = match store.read() {
        Ok(file) => (file.unwrap_or_default(), None),
        Err(e) => (ProviderFile::default(), Some(e)),
    };
    let (master, master_error) = match store.master() {
        Ok(master) => {
            let error = check_master(&file, master.as_ref()).err();
            (master, error)
        }
        Err(e) => (None, Some(e)),
    };
    // A list that Beaver cannot read counts as no list.
    let lists = Cache::read(&store.models_path()).unwrap_or_default();
    let pauses = read_pauses(&store.key_state_path());
    let providers = file
        .providers
        .iter()
        .map(|provider| provider_view(provider, master.as_ref(), &lists, &pauses, now_ms))
        .collect();
    Ok(View {
        providers,
        selected: file.selected,
        beaver_key: file.beaver_key_sha256.is_some(),
        error: read_error.or(master_error).map(|e| e.to_string()),
        proxy_url: state.proxy_url().ok(),
        path: store.path().display().to_string(),
        presets: &PRESETS,
        plugin_enabled: plugin_enabled(state),
    })
}

/// The state of the page now. A pause that ended does not show.
pub(super) fn view(state: &Manage) -> Result<View, Failure> {
    view_at(state, now_ms())
}

pub(super) async fn show(State(state): State<Shared>) -> Result<Json<View>, Failure> {
    blocking(move || view(&state).map(Json)).await
}

/// Makes one change, then replies with the new state.
pub(super) async fn change(
    State(state): State<Shared>,
    body: Result<Json<Change>, JsonRejection>,
) -> Result<Json<View>, Failure> {
    let change = accept(body)?;
    let lock = state.write_lock().await;
    blocking(move || {
        let _lock = lock;
        store(&state)?.change(change).map_err(failure)?;
        view(&state).map(Json)
    })
    .await
}

pub(super) async fn beaver_key(
    State(state): State<Shared>,
    body: Result<Json<NewKey>, JsonRejection>,
) -> Result<Json<BeaverKey>, Failure> {
    accept(body)?;
    let lock = state.write_lock().await;
    blocking(move || {
        let _lock = lock;
        let key = store(&state)?.new_beaver_key().map_err(failure)?;
        Ok(Json(BeaverKey { key }))
    })
    .await
}
