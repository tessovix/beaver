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

/// Refuses a request that is not local or not a `GET`, and adds the security headers.
pub(super) async fn guard(State(port): State<u16>, request: Request, next: Next) -> Response {
    let mut response = match refusal(request.method(), request.headers(), port) {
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

/// The reason to refuse a request, if there is one.
fn refusal(method: &Method, headers: &HeaderMap, port: u16) -> Option<(StatusCode, &'static str)> {
    let mut hosts = headers.get_all(header::HOST).iter();
    let local = match (hosts.next(), hosts.next()) {
        (Some(host), None) => host.to_str().is_ok_and(|h| is_local_host(h, port)),
        _ => false,
    };
    if !local {
        return Some((StatusCode::FORBIDDEN, "the Host header is not local"));
    }
    (method != Method::GET).then_some((StatusCode::METHOD_NOT_ALLOWED, "only GET is permitted"))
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
