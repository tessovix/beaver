//! Start of the proxy: files and listener.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context as _;
use axum::Router;
use tokio::net::TcpListener;

use super::host::protect;
use super::keys::watch_providers;
use super::reload::{RELOAD_EVERY, watch_local};
use super::{LocalSource, ServeConfig, router};
use crate::models::spawn_updates;
use crate::paths::{config_dir, data_dir, default_profile_path, load_or_create_salt};
use crate::price::Prices;
use crate::profile::spawn_writer;
use crate::providers::Store;

/// Runs the proxy on `listen` until it stops. `profile` defaults to `<data dir>/profile.jsonl`.
/// `container` is true in container mode.
pub async fn run(
    listen: &str,
    profile: Option<PathBuf>,
    local: LocalSource,
    container: bool,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    let address = listener.local_addr().context("cannot read the address")?;
    let app = prepare(profile, local, address.port())?;
    run_on(listener, app, container).await
}

/// Opens the files of the proxy and builds its router. `port` is the port of its listener. Call
/// it in a Tokio runtime.
pub fn prepare(profile: Option<PathBuf>, local: LocalSource, port: u16) -> anyhow::Result<Router> {
    let dir = data_dir().ok_or_else(|| {
        anyhow::anyhow!("cannot find data dir: set XDG_DATA_HOME or HOME (LOCALAPPDATA on Windows)")
    })?;
    let path = profile.unwrap_or_else(|| default_profile_path(&dir));
    let salt = load_or_create_salt(&dir).context("cannot read or create install salt")?;
    let rows = spawn_writer(&path).context("cannot open profile file")?;
    let (anthropic_base, openai_base) = ServeConfig::bases_from_env();
    let local = watch_local(local, RELOAD_EVERY).context("cannot load the local model setting")?;
    if let Some(local) = local.borrow().as_ref() {
        tracing::info!(model = local.model(), url = %local.base(), "local model on");
    }
    tracing::info!(profile = %path.display(), "request profile");
    // With no config directory, there is no saved provider.
    let config = config_dir();
    let store = config
        .as_deref()
        .map(|config| Store::from_env(config, &dir));
    if let Some(config) = &config {
        spawn_updates(Store::from_env(config, &dir), port);
    }
    let providers = watch_providers(store, RELOAD_EVERY);
    let key_store = config.map(|config| Arc::new(Store::from_env(&config, &dir)));
    router(ServeConfig {
        anthropic_base,
        openai_base,
        salt,
        prices: Prices::load(&dir),
        rows,
        local,
        providers,
        listen_port: port,
        key_store,
    })
    .context("cannot start the HTTP client")
}

/// Serves the proxy router `app` on `listener` until it stops. A listener on a loopback address,
/// and each listener in a container, accepts only a local `Host` name.
pub async fn run_on(listener: TcpListener, app: Router, container: bool) -> anyhow::Result<()> {
    let listen = listener.local_addr().context("cannot read the address")?;
    let app = protect(app, listen, container);
    tracing::info!(%listen, "beaver serving");
    axum::serve(listener, app).await.context("server error")
}
