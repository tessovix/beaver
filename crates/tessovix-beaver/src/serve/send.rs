//! The send of one client request: one try, or the tries of rotation, then the reply to the
//! client.

use std::pin::Pin;
use std::time::Instant;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use reqwest::Client;
use tokio_stream::Stream;

use super::guard::{self, Guard, Tapped};
use super::rotate::{self, Keeper};
use super::{AppState, DROP_HEADERS, error_response};
use crate::providers::Upstream;
use crate::usage::UsageTap;

const ALL_PAUSED: &str = "Each key of the selected provider is paused after a limit or a key \
     error. Try again later, or see the Providers page of Beaver.";

/// The body of a reply of an upstream.
pub(super) type UpstreamStream = Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>;

/// The reply of an upstream. No byte of it went to the client.
pub(super) struct Reply {
    pub(super) status: StatusCode,
    pub(super) headers: HeaderMap,
    pub(super) body: UpstreamStream,
}

impl From<reqwest::Response> for Reply {
    fn from(mut up: reqwest::Response) -> Self {
        Self {
            status: up.status(),
            headers: std::mem::take(up.headers_mut()),
            body: Box::pin(up.bytes_stream()),
        }
    }
}

/// One client request that is ready to go out.
pub(super) struct Call<'a> {
    pub(super) method: Method,
    pub(super) url: String,
    pub(super) headers: HeaderMap,
    pub(super) body: Bytes,
    /// The saved provider that gets the request.
    pub(super) saved: Option<&'a Upstream>,
    /// With rotation, the first key. See [`first_key`].
    pub(super) first: Option<usize>,
    /// True for a request to the local engine.
    pub(super) local: bool,
    pub(super) started: Instant,
}

/// The first key of a request to a provider with rotation. `None`: no rotation. The error is
/// the number of seconds until a key is free: then nothing goes out.
pub(super) fn first_key(
    keeper: &Keeper,
    saved: Option<&Upstream>,
    now_ms: u64,
) -> Result<Option<usize>, u64> {
    saved
        .filter(|upstream| !upstream.keys.is_empty())
        .map(|upstream| keeper.first(&upstream.keys, now_ms))
        .transpose()
}

/// The reply of Beaver if each key is paused.
pub(super) fn paused(seconds: u64) -> Response {
    tracing::warn!("refused a request: each key is paused");
    let status = StatusCode::TOO_MANY_REQUESTS;
    let mut reply = error_response(status, ALL_PAUSED, "rate_limit_error");
    let seconds = HeaderValue::from(seconds);
    reply.headers_mut().insert(header::RETRY_AFTER, seconds);
    reply
}

/// One request to an upstream.
async fn once(
    client: &Client,
    method: Method,
    url: &str,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Reply, reqwest::Error> {
    let request = client
        .request(method, url)
        .body(body)
        .headers(headers)
        .header(header::ACCEPT_ENCODING, "identity");
    request.send().await.map(Reply::from)
}

/// Sends the request, and returns the (tapped) reply of the upstream.
pub(super) async fn send(st: &AppState, call: Call<'_>, mut guard: Option<Guard>) -> Response {
    let Call {
        method,
        url,
        headers,
        body,
        saved,
        first,
        local,
        started,
    } = call;
    let client = st.client(saved);
    let result = match saved.zip(first) {
        Some((upstream, first)) => {
            rotate::tries(&st.keeper, upstream, first, started, |key| {
                let mut headers = headers.clone();
                headers.insert(upstream.auth.0.clone(), key.auth.clone());
                once(client, method.clone(), &url, headers, body.clone())
            })
            .await
        }
        None => once(client, method, &url, headers, body).await,
    };
    let up = match result {
        Ok(up) => up,
        Err(e) => {
            // No fallback: a request for the local model must not go to the provider.
            let reason = if local {
                "local engine unreachable"
            } else {
                "upstream unreachable"
            };
            tracing::warn!(error = %e, "{reason}");
            if let Some(g) = &mut guard {
                g.row.status = StatusCode::BAD_GATEWAY.as_u16();
                g.row.error = Some("upstream_unreachable".to_owned());
                g.finished = true;
            }
            return error_response(StatusCode::BAD_GATEWAY, reason, "bad_gateway");
        }
    };
    if saved.is_some() && up.status.is_redirection() {
        return guard::refuse_redirect(guard);
    }
    if let Some(g) = &mut guard {
        g.row.status = up.status.as_u16();
    }
    let sse = up
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    if let Some(g) = &mut guard {
        g.tap = Some(UsageTap::new(sse));
    }

    let mut resp = Response::builder().status(up.status);
    for (name, value) in &up.headers {
        if !DROP_HEADERS.contains(&name.as_str()) {
            resp = resp.header(name, value);
        }
    }
    let stream = Tapped {
        inner: up.body,
        guard,
    };
    resp.body(Body::from_stream(stream)).unwrap_or_else(|_| {
        error_response(
            StatusCode::BAD_GATEWAY,
            "bad upstream response",
            "bad_gateway",
        )
    })
}
