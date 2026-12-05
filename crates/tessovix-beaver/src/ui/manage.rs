//! The routes that read or change the setup, the providers, or the provider catalog. Each one
//! needs the token of this run.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Json, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::guard::single;
use super::token::Token;
use super::{agents, catalog, config, models, providers};
use crate::autostart::{LoginStart, SystemLogin};
use crate::catalog::Source as CatalogSource;
use crate::container::Place;
use crate::paths::data_dir;
use crate::ports::{Override, local_url};
use crate::providers::Store;
use crate::serve::error_response;
use crate::settings::Settings;

#[cfg(test)]
mod tests;

const TOKEN_HEADER: &str = "x-beaver-token";
pub(super) const MAX_BODY_BYTES: usize = 16 * 1024;

/// Reads one environment variable for the page.
pub type EnvReader = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// What the page uses on this machine. Tests give invented values.
pub struct Machine {
    /// The settings file.
    pub settings_path: PathBuf,
    /// True on Windows. It selects the config files of the agents.
    pub windows: bool,
    /// Reads one environment variable.
    pub env: EnvReader,
    /// The start at login.
    pub login: Box<dyn LoginStart>,
    /// Where the program runs. In a container, it limits the files that the page can change.
    pub place: Place,
    /// The saved providers. `None` if the data directory is not known.
    pub providers: Option<Store>,
    /// Where the provider catalog comes from.
    pub catalog: CatalogSource,
    /// The data directory, with the profile and the delegation records. `None` if not known.
    pub data_dir: Option<PathBuf>,
}

impl Machine {
    /// This machine at `place`, with the settings file at `settings_path`.
    pub fn system(settings_path: PathBuf, place: Place) -> Self {
        // The provider file is in the config directory, next to the settings file.
        let data = data_dir();
        let providers = settings_path
            .parent()
            .zip(data.as_deref())
            .map(|(config, data)| Store::from_env(config, data));
        Self {
            providers,
            data_dir: data,
            catalog: CatalogSource::pinned(),
            settings_path,
            windows: cfg!(windows),
            env: Box::new(|name| std::env::var(name).ok().filter(|v| !v.is_empty())),
            login: Box::new(SystemLogin),
            place,
        }
    }
}

/// The proxy that the page reports, and the ports that replace the saved ports.
#[derive(Debug, Clone, Copy)]
pub struct RunInfo {
    /// The port of the proxy in this process, if there is one.
    pub own_port: Option<u16>,
    /// The proxy port that applied when this process started.
    pub start_port: u16,
    /// What replaces the saved proxy port.
    pub proxy_override: Option<Override>,
    /// What replaces the saved page port.
    pub ui_override: Option<Override>,
}

/// State of the management routes.
pub(super) struct Manage {
    pub(super) machine: Machine,
    pub(super) run: RunInfo,
    pub(super) ui_port: u16,
    pub(super) token: Token,
    /// Lets only one write run at a time.
    writes: Arc<Mutex<()>>,
}

pub(super) type Shared = Arc<Manage>;

impl Manage {
    pub(super) fn new(machine: Machine, run: RunInfo, ui_port: u16) -> Self {
        Self {
            machine,
            run,
            ui_port,
            token: Token::new(),
            writes: Arc::default(),
        }
    }

    /// The settings on the disk. The error tells the user how to repair the file.
    pub(super) fn settings(&self) -> Result<Settings, Failure> {
        Settings::load(&self.machine.settings_path).map_err(|e| {
            let message = format!("{e}. Save the settings to replace the file.");
            Failure::internal(message, &e)
        })
    }

    /// The proxy URL that the agents use: the override, else the saved port.
    pub(super) fn proxy_url(&self) -> Result<String, Failure> {
        let port = match self.run.proxy_override {
            Some(over) => over.port,
            None => self.settings()?.port,
        };
        Ok(local_url(port))
    }

    /// Each port that the proxy of this machine can use. A saved key never goes to one.
    pub(super) fn proxy_ports(&self) -> Vec<u16> {
        let saved = match self.run.proxy_override {
            Some(over) => Some(over.port),
            None => self.settings().ok().map(|settings| settings.port),
        };
        let running = [Some(self.run.start_port), self.run.own_port, saved];
        running.into_iter().flatten().collect()
    }

    /// The lock for a write. Move it into the blocking task.
    pub(super) async fn write_lock(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.writes).lock_owned().await
    }
}

/// A reply that reports a problem, in the OpenAI error format.
#[derive(Debug)]
pub(super) struct Failure {
    status: StatusCode,
    message: String,
}

impl Failure {
    pub(super) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    /// Logs the cause. The client gets only `message`.
    pub(super) fn internal(message: impl Into<String>, cause: &dyn std::fmt::Display) -> Self {
        let message = message.into();
        tracing::warn!(error = %cause, "{message}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let kind = match self.status {
            StatusCode::UNAUTHORIZED => "authentication_error",
            StatusCode::CONFLICT => "conflict_error",
            status if status.is_server_error() => "server_error",
            _ => "invalid_request_error",
        };
        error_response(self.status, &self.message, kind)
    }
}

/// The body of a `POST`, or the reply for a body that is not correct.
pub(super) fn accept<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, Failure> {
    body.map(|Json(value)| value).map_err(|rejection| {
        let status = rejection.status();
        let message = match status {
            StatusCode::PAYLOAD_TOO_LARGE => "the body is larger than 16 KiB",
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "the content type must be application/json",
            _ => "the body is not the expected JSON",
        };
        Failure::new(status, message)
    })
}

/// Runs file and process work away from the server threads.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Failure::internal("the task stopped", &e))?
}

pub(super) async fn require_token(
    State(state): State<Shared>,
    request: Request,
    next: Next,
) -> Response {
    let given = single(request.headers(), TOKEN_HEADER);
    if given.is_some_and(|given| state.token.matches(given.as_bytes())) {
        return next.run(request).await;
    }
    tracing::warn!(reason = "token", "request refused");
    let message = "the token is missing or not correct: open the address that beaver prints";
    Failure::new(StatusCode::UNAUTHORIZED, message).into_response()
}

pub(super) fn routes(state: Shared) -> Router {
    Router::new()
        .route("/api/agents", get(agents::list))
        .route("/api/agents/preview", post(agents::preview))
        .route("/api/agents/apply", post(agents::apply))
        .route("/api/settings", get(config::show).post(config::save))
        .route("/api/autostart", post(config::autostart))
        .route(
            "/api/providers",
            get(providers::show).post(providers::change),
        )
        .route("/api/providers/beaver-key", post(providers::beaver_key))
        .route("/api/providers/models", post(models::update))
        .route("/api/catalog", get(catalog::show))
        .route("/api/catalog/refresh", post(catalog::refresh))
        .route_layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            require_token,
        ))
        .with_state(state)
}
