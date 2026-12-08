//! The local web page of Beaver: the meter report, the money view, the agents, and the settings.
//!
//! The server listens on a loopback address only. In container mode, it can also listen on
//! `0.0.0.0`: the container publishes the port on a loopback address of the host. Each request
//! needs a local `Host` header, so that another web page cannot reach it with DNS rebinding. It
//! sends no CORS header. A `POST` needs the origin of this page. The routes that read or change
//! the setup, the money numbers, the cost breakdown, the providers, or the provider catalog need a
//! token that is new for each run. The page and its files are in the program.

mod agents;
mod api;
mod breakdown;
mod catalog;
mod config;
mod guard;
mod manage;
mod models;
mod money;
mod providers;
mod telemetry;
mod token;

#[cfg(test)]
mod harness;
#[cfg(test)]
mod tests;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::http::{StatusCode, header};
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::get;
use tokio::net::TcpListener;

use crate::browser::open_browser;
use crate::container::Place;
use crate::meter::Source;
use crate::serve::error_response;
use manage::Manage;

pub use manage::{EnvReader, Machine, RunInfo};

const INDEX_HTML: &str = include_str!("ui/assets/index.html");
const APP_CSS: &str = include_str!("ui/assets/app.css");
const APP_JS: &str = include_str!("ui/assets/app.js");
const REPORT_TABLES_JS: &str = include_str!("ui/assets/report-tables.js");
const REPORT_NOTES_JS: &str = include_str!("ui/assets/report-notes.js");
const HEATMAP_JS: &str = include_str!("ui/assets/heatmap.js");
const AGENTS_JS: &str = include_str!("ui/assets/agents.js");
const SETTINGS_JS: &str = include_str!("ui/assets/settings.js");
const PROVIDERS_JS: &str = include_str!("ui/assets/providers.js");
const MODELS_JS: &str = include_str!("ui/assets/models.js");
const CATALOG_JS: &str = include_str!("ui/assets/catalog.js");
const ROTATION_JS: &str = include_str!("ui/assets/rotation.js");
const MONEY_JS: &str = include_str!("ui/assets/money.js");
const BREAKDOWN_JS: &str = include_str!("ui/assets/breakdown.js");
const SHELL_CSS: &str = include_str!("ui/assets/shell.css");
const SHELL_JS: &str = include_str!("ui/assets/shell.js");
const HOME_JS: &str = include_str!("ui/assets/home.js");
const PROVIDERS_GRID_JS: &str = include_str!("ui/assets/providers-grid.js");
const ADD_PROVIDER_JS: &str = include_str!("ui/assets/add-provider.js");
const SCRIPT: &str = "text/javascript; charset=utf-8";

/// Takes the address of the page. `flag` is the option that selects it, for the error message.
///
/// Fails if `listen` is not a loopback address (in a container, `0.0.0.0` is also permitted), or
/// if the port is not free.
pub async fn bind(listen: &str, flag: &str, place: &Place) -> Result<TcpListener> {
    let addr = parse_listen(listen, place.is_container())?;
    TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot listen on {addr}: select another port with {flag}"))
}

/// Serves the page on `listener` until the program stops. Prints the address, which holds the
/// token of this run, then opens the browser if `browser` is true.
pub async fn serve(
    listener: TcpListener,
    browser: bool,
    source: Source,
    machine: Machine,
    run: RunInfo,
) -> Result<()> {
    let addr = listener.local_addr().context("cannot read the address")?;
    let manage = Arc::new(Manage::new(machine, run, addr.port()));
    // The fragment stays in the browser: it is not part of a request.
    let shown = shown_address(addr);
    let url = format!("http://{shown}/#token={}", manage.token.reveal());
    println!("Beaver UI: {url}");
    match run.own_port {
        Some(port) => {
            println!("Proxy: http://127.0.0.1:{port}");
            println!("Press Ctrl-C to stop. Ctrl-C also stops the proxy.");
        }
        None => println!("Press Ctrl-C to stop."),
    }
    if browser {
        open_browser(&url);
    }
    axum::serve(listener, router(source, manage))
        .await
        .context("server error")
}

/// The address that the user opens. A listener on all addresses is open at `127.0.0.1`.
fn shown_address(addr: SocketAddr) -> SocketAddr {
    if addr.ip().is_unspecified() {
        SocketAddr::new(Ipv4Addr::LOCALHOST.into(), addr.port())
    } else {
        addr
    }
}

/// Accepts `127.0.0.1` and `[::1]`, which are the addresses that the `Host` check allows. In a
/// container, it also accepts `0.0.0.0`.
fn parse_listen(listen: &str, container: bool) -> Result<SocketAddr> {
    let addr: SocketAddr = listen
        .parse()
        .with_context(|| format!("not an address with a port: {listen}"))?;
    let local = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ];
    let all = container && addr.ip() == IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    if !local.contains(&addr.ip()) && !all {
        bail!("the web page listens only on 127.0.0.1 or [::1], not on {listen}");
    }
    Ok(addr)
}

fn router(source: Source, manage: Arc<Manage>) -> Router {
    let port = manage.ui_port;
    let source = Arc::new(source);
    Router::new()
        .route("/", get(|| asset("text/html; charset=utf-8", INDEX_HTML)))
        .route(
            "/app.css",
            get(|| asset("text/css; charset=utf-8", APP_CSS)),
        )
        .route(
            "/shell.css",
            get(|| asset("text/css; charset=utf-8", SHELL_CSS)),
        )
        .route("/app.js", get(|| asset(SCRIPT, APP_JS)))
        .route("/report-tables.js", get(|| asset(SCRIPT, REPORT_TABLES_JS)))
        .route("/report-notes.js", get(|| asset(SCRIPT, REPORT_NOTES_JS)))
        .route("/heatmap.js", get(|| asset(SCRIPT, HEATMAP_JS)))
        .route("/agents.js", get(|| asset(SCRIPT, AGENTS_JS)))
        .route("/settings.js", get(|| asset(SCRIPT, SETTINGS_JS)))
        .route("/providers.js", get(|| asset(SCRIPT, PROVIDERS_JS)))
        .route("/models.js", get(|| asset(SCRIPT, MODELS_JS)))
        .route("/catalog.js", get(|| asset(SCRIPT, CATALOG_JS)))
        .route("/rotation.js", get(|| asset(SCRIPT, ROTATION_JS)))
        .route("/money.js", get(|| asset(SCRIPT, MONEY_JS)))
        .route("/breakdown.js", get(|| asset(SCRIPT, BREAKDOWN_JS)))
        .route("/shell.js", get(|| asset(SCRIPT, SHELL_JS)))
        .route("/home.js", get(|| asset(SCRIPT, HOME_JS)))
        .route(
            "/providers-grid.js",
            get(|| asset(SCRIPT, PROVIDERS_GRID_JS)),
        )
        .route("/add-provider.js", get(|| asset(SCRIPT, ADD_PROVIDER_JS)))
        .route("/api/summary", get(api::summary))
        .with_state(api::State::new(Arc::clone(&source)))
        .merge(breakdown::routes(Arc::clone(&manage), Arc::clone(&source)))
        .merge(money::routes(Arc::clone(&manage), Arc::clone(&source)))
        .merge(telemetry::routes(Arc::clone(&manage), source))
        .merge(manage::routes(manage))
        .fallback(|| async {
            error_response(StatusCode::NOT_FOUND, "not found", "not_found_error")
        })
        .method_not_allowed_fallback(|| async {
            let status = StatusCode::METHOD_NOT_ALLOWED;
            error_response(
                status,
                "the method is not permitted",
                "invalid_request_error",
            )
        })
        .layer(middleware::from_fn_with_state(port, guard::guard))
}

async fn asset(content_type: &'static str, body: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, content_type)], body)
}
