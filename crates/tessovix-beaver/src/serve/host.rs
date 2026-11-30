//! The `Host` check of the proxy. A web page can point its own host name to this machine (DNS
//! rebinding). Such a request has that name, so the proxy refuses it.

use std::net::{IpAddr, SocketAddr};

use axum::Router;
use axum::extract::Request;
use axum::http::{StatusCode, Version, header};
use axum::middleware::{self, Next};
use axum::response::Response;

use super::error_response;

#[cfg(test)]
mod tests;

const REFUSAL: &str = "Beaver accepts only the host names 127.0.0.1, [::1], and localhost.";

/// Adds the check to `app` for a listener on a loopback address, and for each listener in a
/// container. A native listener on a different address accepts each name.
pub(super) fn protect(app: Router, listen: SocketAddr, container: bool) -> Router {
    if applies(listen.ip(), container) {
        // A layer of the router runs before each route and before the fallback.
        app.layer(middleware::from_fn(check))
    } else {
        app
    }
}

/// True if a listener on `ip` needs the check.
fn applies(ip: IpAddr, container: bool) -> bool {
    container || ip.to_canonical().is_loopback()
}

async fn check(request: Request, next: Next) -> Response {
    // A value that is not text becomes empty, which is not a local name.
    let hosts: Vec<&str> = request
        .headers()
        .get_all(header::HOST)
        .iter()
        .map(|value| value.to_str().unwrap_or_default())
        .collect();
    let target = request.uri().authority().map(|a| a.as_str());
    if !allowed(request.version(), target, &hosts) {
        tracing::warn!("refused a request: the host name is not local");
        return error_response(StatusCode::FORBIDDEN, REFUSAL, "permission_error");
    }
    next.run(request).await
}

/// `target` is the host in the request line (HTTP/1 with a full URL) or `:authority` (HTTP/2).
/// There is one `Host` header at the most, and HTTP/1 needs one. Each name must be local.
fn allowed(version: Version, target: Option<&str>, hosts: &[&str]) -> bool {
    let host = match hosts {
        [] if version >= Version::HTTP_2 => None,
        [host] => Some(*host),
        _ => return false,
    };
    let mut names = target.into_iter().chain(host).peekable();
    names.peek().is_some() && names.all(is_local_name)
}

/// True for `127.0.0.1`, `[::1]` or `localhost`, with a port or without one.
fn is_local_name(host: &str) -> bool {
    let end = if host.starts_with('[') {
        host.find(']').map_or(host.len(), |end| end + 1)
    } else {
        host.find(':').unwrap_or(host.len())
    };
    let (name, rest) = host.split_at(end);
    let local = name == "127.0.0.1" || name == "[::1]" || name.eq_ignore_ascii_case("localhost");
    let port = rest.is_empty()
        || rest
            .strip_prefix(':')
            .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    local && port
}
