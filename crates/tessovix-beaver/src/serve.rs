//! Proxy: forwards agent requests unchanged and records one profile row each. A request that
//! names the local model goes to the engine of the user. A request with the Beaver key goes to a
//! saved provider with its saved key. With rotation, such a request can move to the next key.
//! A Claude subscription sign-in is refused.

use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::price::Prices;
use crate::profile::{Api, Row, extract};
use crate::providers::{Snapshot, Store};

mod access;
mod credential;
mod free;
mod guard;
mod health;
mod host;
mod keys;
mod local;
mod reload;
mod rotate;
mod run;
#[cfg(test)]
mod seller_tests;
mod send;
mod state;

pub use health::{healthy, is_beaver_at, is_local_beaver};
pub use keys::watch_providers;
pub use local::{LocalBackend, LocalBackendError};
pub use reload::LocalSource;
pub(crate) use rotate::{Pause, read_pauses};
pub use run::{prepare, run, run_on};
pub(crate) use state::builder as client_builder;

use access::Caller;
use guard::Guard;
use state::{AppState, state};

const ANTHROPIC_DEFAULT: &str = "https://api.anthropic.com";
const OPENAI_DEFAULT: &str = "https://api.openai.com";
const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;
/// Route name of a profile row that stayed on the local engine.
const ROUTE_LOCAL: &str = "local";

/// Hop-by-hop headers (RFC 9110) plus the ones Beaver sets itself.
const DROP_HEADERS: [&str; 11] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

/// Proxy configuration.
pub struct ServeConfig {
    pub anthropic_base: String,
    pub openai_base: String,
    pub salt: String,
    pub prices: Prices,
    pub rows: mpsc::Sender<Row>,
    /// Engine of the user for one model name; `None` sends each request to the provider. The
    /// sender can change the value while the proxy runs.
    pub local: watch::Receiver<Option<LocalBackend>>,
    /// The saved providers and the Beaver key. See [`watch_providers`].
    pub providers: watch::Receiver<Arc<Snapshot>>,
    /// The port of the proxy. A saved provider at this port of this machine gets nothing.
    pub listen_port: u16,
    /// Where key rotation saves a key that it turns off, and its pauses. `None`: they stay in
    /// memory.
    pub key_store: Option<Arc<Store>>,
}

impl ServeConfig {
    /// Upstream bases from `BEAVER_ANTHROPIC_BASE` / `BEAVER_OPENAI_BASE` or the real APIs.
    pub fn bases_from_env() -> (String, String) {
        let get = |k: &str, d: &str| {
            std::env::var(k)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| d.to_owned())
                .trim_end_matches('/')
                .to_owned()
        };
        (
            get("BEAVER_ANTHROPIC_BASE", ANTHROPIC_DEFAULT),
            get("BEAVER_OPENAI_BASE", OPENAI_DEFAULT),
        )
    }
}

/// Anthropic's version header selects the upstream, whatever the route.
fn is_anthropic(headers: &HeaderMap) -> bool {
    headers.contains_key("anthropic-version")
}

/// Builds the router. Fails if the HTTP client cannot start.
pub fn router(cfg: ServeConfig) -> Result<Router, reqwest::Error> {
    let router = Router::new()
        .route(health::HEALTH_PATH, get(|| async { "ok" }))
        .route("/v1/messages", post(messages))
        .route("/v1/responses", post(responses))
        .route("/v1/chat/completions", post(chat))
        .fallback(other)
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        .with_state(state(cfg)?);
    Ok(router)
}

pub(crate) fn error_response(status: StatusCode, message: &str, kind: &str) -> Response {
    let body = json!({"error": {"message": message, "type": kind}});
    let mut resp = Response::new(Body::from(body.to_string()));
    *resp.status_mut() = status;
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    resp
}

async fn messages(State(st): State<AppState>, uri: Uri, h: HeaderMap, body: Bytes) -> Response {
    forward(st, Some(Api::AnthropicMessages), Method::POST, uri, h, body).await
}

async fn responses(State(st): State<AppState>, uri: Uri, h: HeaderMap, body: Bytes) -> Response {
    forward(st, Some(Api::OpenaiResponses), Method::POST, uri, h, body).await
}

/// Every other path/method is forwarded unprofiled (e.g. `count_tokens`, `GET /v1/models`).
async fn other(
    State(st): State<AppState>,
    m: Method,
    uri: Uri,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    forward(st, None, m, uri, h, body).await
}

async fn chat(State(st): State<AppState>, uri: Uri, h: HeaderMap, body: Bytes) -> Response {
    forward(st, Some(Api::OpenaiChat), Method::POST, uri, h, body).await
}

fn header_str<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name)?.to_str().ok()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn elapsed_ms(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Forwards one request and returns the (tapped) upstream response.
async fn forward(
    st: AppState,
    api: Option<Api>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // The borrow of the channel ends with this statement, before any `.await`.
    let providers = Arc::clone(&st.cfg.providers.borrow());
    let target = uri.path_and_query().map_or(uri.path(), |pq| pq.as_str());
    let caller = match access::admit(&headers, target, &providers, &st.cfg.anthropic_base) {
        Ok(caller) => caller,
        Err(refusal) => return access::reply(refusal),
    };
    let started = Instant::now();
    let base = if is_anthropic(&headers) {
        &st.cfg.anthropic_base
    } else {
        &st.cfg.openai_base
    };
    let session_hdr =
        header_str(&headers, "session_id").or_else(|| header_str(&headers, "x-session-id"));
    let has_local = st.cfg.local.borrow().is_some();
    let value = (api.is_some() || has_local)
        .then(|| serde_json::from_slice::<Value>(&body).ok())
        .flatten();
    let features = api.map(|api| {
        let features = value.as_ref().map(|v| extract(api, v));
        (api, features.unwrap_or_default())
    });
    // The token count routes have no profile row, but they carry the prompt too.
    // The borrow of the setting ends with this statement, before any `.await`.
    let local = st.cfg.local.borrow().as_ref().and_then(|local| {
        let model = value.as_ref()?.get("model")?.as_str()?;
        local.target(&method, uri.path(), model)
    });
    // A request for the local model needs no saved provider.
    let saved = if local.is_none() && caller == Caller::Beaver {
        let (port, path) = (st.cfg.listen_port, uri.path());
        let found = access::upstream(&providers, path, &headers, port).map_err(access::reply);
        match found {
            Ok(up) => match free::stop(up, &method, path, &headers, &body, now_ms()) {
                Some(reply) => return reply,
                None => Some(up),
            },
            Err(reply) => return reply,
        }
    } else {
        None
    };
    // If each key is paused, nothing goes out.
    let first = match send::first_key(&st.keeper, saved, now_ms()) {
        Ok(first) => first,
        Err(seconds) => return send::paused(seconds),
    };
    let guard = features.map(|(api, f)| {
        let mut guard = Guard::new(&st, api, &f, &headers, session_hdr, started);
        if let Some(upstream) = saved {
            guard.use_saved(upstream);
        }
        if local.is_some() {
            guard.row.route = ROUTE_LOCAL.to_owned();
            guard.row.route_reason = "local_model".to_owned();
        }
        guard
    });

    let is_local = local.is_some();
    let (url, sent) = match (local, saved) {
        (Some(url), _) => (url, LocalBackend::headers(&headers)),
        (None, Some(upstream)) => {
            let url = format!("{}{target}", upstream.base);
            (url, access::saved_headers(&headers, upstream))
        }
        (None, None) => (
            format!("{base}{target}"),
            access::provider_headers(&headers),
        ),
    };
    let call = send::Call {
        method,
        url,
        headers: sent,
        body,
        saved,
        first,
        local: is_local,
        started,
    };
    send::send(&st, call, guard).await
}
