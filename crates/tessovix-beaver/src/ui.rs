//! `beaver ui`: a local web page that shows the meter report.
//!
//! The server listens on a loopback address only. It accepts only `GET` with a local `Host`
//! header, so that another web page cannot reach it with DNS rebinding. It sends no CORS header.
//! The page and its files are in the program. The server sends only the meter fields.

mod api;
mod guard;

#[cfg(test)]
mod tests;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::http::{StatusCode, header};
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::get;
use tokio::net::TcpListener;

use crate::browser::open_browser;
use crate::meter::Source;
use crate::serve::error_response;

/// Default address of the page.
pub const DEFAULT_UI_LISTEN: &str = "127.0.0.1:4001";

const INDEX_HTML: &str = include_str!("ui/assets/index.html");
const APP_CSS: &str = include_str!("ui/assets/app.css");
const APP_JS: &str = include_str!("ui/assets/app.js");

/// Serves the page on `listen` until the program stops. Prints the address first.
///
/// Fails if `listen` is not a loopback address, or if the port is not free.
pub async fn run(listen: &str, browser: bool, source: Source) -> Result<()> {
    let addr = parse_listen(listen)?;
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot listen on {addr}: select another port with --listen"))?;
    let addr = listener.local_addr().context("cannot read the address")?;
    let url = format!("http://{addr}/");
    println!("Beaver UI: {url}");
    println!("Press Ctrl-C to stop.");
    if browser {
        open_browser(&url);
    }
    axum::serve(listener, router(source, addr.port()))
        .await
        .context("server error")
}

/// Accepts `127.0.0.1` and `[::1]` only. These are the addresses that the `Host` check allows.
fn parse_listen(listen: &str) -> Result<SocketAddr> {
    let addr: SocketAddr = listen
        .parse()
        .with_context(|| format!("not an address with a port: {listen}"))?;
    let local = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ];
    if !local.contains(&addr.ip()) {
        bail!("beaver ui listens only on 127.0.0.1 or [::1], not on {listen}");
    }
    Ok(addr)
}

fn router(source: Source, port: u16) -> Router {
    Router::new()
        .route("/", get(|| asset("text/html; charset=utf-8", INDEX_HTML)))
        .route(
            "/app.css",
            get(|| asset("text/css; charset=utf-8", APP_CSS)),
        )
        .route(
            "/app.js",
            get(|| asset("text/javascript; charset=utf-8", APP_JS)),
        )
        .route("/api/summary", get(api::summary))
        .fallback(|| async {
            error_response(StatusCode::NOT_FOUND, "not found", "not_found_error")
        })
        .with_state(api::State::new(source))
        .layer(middleware::from_fn_with_state(port, guard::guard))
}

async fn asset(content_type: &'static str, body: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, content_type)], body)
}
