//! The checks of each request and the security headers of each reply.

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::serve::error_response;

const SECURITY_HEADERS: [(HeaderName, &str); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
    ),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::REFERRER_POLICY, "no-referrer"),
    (header::CACHE_CONTROL, "no-store"),
];

/// The only routes that accept a `POST`.
const POST_PATHS: [&str; 9] = [
    "/api/agents/preview",
    "/api/agents/apply",
    "/api/settings",
    "/api/autostart",
    "/api/providers",
    "/api/providers/beaver-key",
    "/api/providers/models",
    "/api/catalog/refresh",
    "/api/telemetry",
];

/// Refuses a request that is not local, or has a method or origin that is not permitted, and
/// adds the security headers.
pub(super) async fn guard(State(port): State<u16>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let mut response = match refusal(request.method(), path, request.headers(), port) {
        Some((status, message)) => {
            tracing::warn!(
                status = status.as_u16(),
                reason = message,
                "request refused"
            );
            error_response(status, message, "invalid_request_error")
        }
        None => next.run(request).await,
    };
    for (name, value) in SECURITY_HEADERS {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}

/// The value of a header that occurs exactly one time, as text.
pub(super) fn single(headers: &HeaderMap, name: impl header::AsHeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().ok(),
        _ => None,
    }
}

/// The reason to refuse a request, if there is one.
fn refusal(
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    port: u16,
) -> Option<(StatusCode, &'static str)> {
    let Some(host) = single(headers, header::HOST).filter(|h| is_local_host(h, port)) else {
        return Some((StatusCode::FORBIDDEN, "the Host header is not local"));
    };
    if method == Method::GET {
        return None;
    }
    if method != Method::POST || !POST_PATHS.contains(&path) {
        let status = StatusCode::METHOD_NOT_ALLOWED;
        return Some((status, "the method is not permitted"));
    }
    // A browser sends the origin with each `POST`. Another web page has a different origin.
    let same = single(headers, header::ORIGIN)
        .is_some_and(|origin| origin.strip_prefix("http://") == Some(host));
    (!same).then_some((StatusCode::FORBIDDEN, "the Origin header is not this page"))
}

/// True if `host` is a local name with the port of the server.
pub(super) fn is_local_host(host: &str, port: u16) -> bool {
    let Some((name, host_port)) = host.rsplit_once(':') else {
        return false;
    };
    let local_name =
        name == "127.0.0.1" || name == "[::1]" || name.eq_ignore_ascii_case("localhost");
    local_name && host_port == port.to_string()
}
