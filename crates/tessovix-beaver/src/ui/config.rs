//! `/api/settings` and `/api/autostart`.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Json, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::manage::{Failure, Manage, RunInfo, Shared, accept, blocking};
use crate::container::NO_AUTOSTART;
use crate::ports::{Source, effective, local_url};
use crate::serve::healthy;
use crate::settings::Settings;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ProxyState {
    ThisProcess,
    OtherProcess,
    Stopped,
}

#[derive(Serialize)]
struct Proxy {
    url: String,
    state: ProxyState,
    /// A restart changes the port of the proxy.
    restart_needed: bool,
    /// What replaces the saved port.
    #[serde(rename = "override")]
    source: Option<Source>,
}

#[derive(Serialize)]
struct Page {
    /// The port in use.
    port: u16,
    /// A restart changes the port of the page.
    restart_needed: bool,
    /// What replaces the saved port.
    #[serde(rename = "override")]
    source: Option<Source>,
}

#[derive(Serialize)]
pub(super) struct View {
    settings: Settings,
    path: String,
    /// `None` if the system gives no answer, and in a container.
    autostart: Option<bool>,
    /// True in container mode, which has no autostart.
    container: bool,
    proxy: Proxy,
    ui: Page,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Toggle {
    on: bool,
}

#[derive(Serialize)]
pub(super) struct Done {
    message: String,
}

/// Finds the proxy: in this process, at the port that applies now, or at the port of the start.
async fn proxy(run: RunInfo, saved: u16) -> Proxy {
    let next = effective(run.proxy_override, saved);
    let (port, state) = match run.own_port {
        Some(port) => (port, ProxyState::ThisProcess),
        None if healthy(next).await => (next, ProxyState::OtherProcess),
        None if run.start_port != next && healthy(run.start_port).await => {
            (run.start_port, ProxyState::OtherProcess)
        }
        None => (next, ProxyState::Stopped),
    };
    Proxy {
        url: local_url(port),
        state,
        restart_needed: port != next,
        source: run.proxy_override.map(|over| over.source),
    }
}

/// The port of this page. An override stays after a restart.
fn page(run: RunInfo, port: u16, saved: u16) -> Page {
    Page {
        port,
        restart_needed: port != effective(run.ui_override, saved),
        source: run.ui_override.map(|over| over.source),
    }
}

async fn view(state: Shared, settings: Settings) -> Result<Json<View>, Failure> {
    let proxy = proxy(state.run, settings.port).await;
    let ui = page(state.run, state.ui_port, settings.ui_port);
    blocking(move || {
        let machine = &state.machine;
        let container = machine.place.is_container();
        let autostart = (!container)
            .then(|| machine.login.is_enabled())
            .and_then(|enabled| {
                enabled
                    .inspect_err(|e| tracing::warn!(error = ?e, "cannot read the start at login"))
                    .ok()
            });
        Ok(Json(View {
            settings,
            path: machine.settings_path.display().to_string(),
            autostart,
            container,
            proxy,
            ui,
        }))
    })
    .await
}

pub(super) async fn show(State(state): State<Shared>) -> Result<Json<View>, Failure> {
    let reader = Shared::clone(&state);
    let settings = blocking(move || reader.settings()).await?;
    view(state, settings).await
}

/// The limits of the file. With the overrides of this run, the two ports must stay different.
fn check(settings: &Settings, state: &Manage) -> Result<(), Failure> {
    let refuse = |message: String| Failure::new(StatusCode::BAD_REQUEST, message);
    settings.validate().map_err(|e| refuse(e.to_string()))?;
    let run = state.run;
    if effective(run.proxy_override, settings.port) == effective(run.ui_override, settings.ui_port)
    {
        return Err(refuse(
            "with the port that a flag or a variable sets, the proxy and the web page would \
             use the same port"
                .to_owned(),
        ));
    }
    Ok(())
}

pub(super) async fn save(
    State(state): State<Shared>,
    body: Result<Json<Settings>, JsonRejection>,
) -> Result<Json<View>, Failure> {
    let settings = accept(body)?;
    check(&settings, &state)?;
    let lock = state.write_lock().await;
    let writer = Shared::clone(&state);
    let settings = blocking(move || {
        let _lock = lock;
        settings
            .save(&writer.machine.settings_path)
            .map_err(|e| Failure::internal(e.to_string(), &format!("{e:?}")))?;
        Ok(settings)
    })
    .await?;
    view(state, settings).await
}

pub(super) async fn autostart(
    State(state): State<Shared>,
    body: Result<Json<Toggle>, JsonRejection>,
) -> Result<Json<Done>, Failure> {
    let toggle = accept(body)?;
    if state.machine.place.is_container() {
        return Err(Failure::new(StatusCode::FORBIDDEN, NO_AUTOSTART));
    }
    let lock = state.write_lock().await;
    blocking(move || {
        let _lock = lock;
        let message = state.machine.login.register(toggle.on).map_err(|e| {
            Failure::internal("cannot change the start at login", &format!("{e:#}"))
        })?;
        Ok(Json(Done { message }))
    })
    .await
}
