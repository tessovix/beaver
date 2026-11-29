//! Start of the proxy: files and listener.

use anyhow::Context as _;
use tokio::net::TcpListener;

use super::{LocalBackend, ServeConfig, router};
use crate::paths::{data_dir, default_profile_path, load_or_create_salt};
use crate::price::Prices;
use crate::profile::spawn_writer;

/// Runs the proxy on `listen` until it stops. `profile` defaults to `<data dir>/profile.jsonl`.
pub async fn run(
    listen: &str,
    profile: Option<std::path::PathBuf>,
    local: Option<LocalBackend>,
) -> anyhow::Result<()> {
    let dir = data_dir().ok_or_else(|| {
        anyhow::anyhow!("cannot find data dir: set XDG_DATA_HOME or HOME (LOCALAPPDATA on Windows)")
    })?;
    let path = profile.unwrap_or_else(|| default_profile_path(&dir));
    let salt = load_or_create_salt(&dir).context("cannot read or create install salt")?;
    let rows = spawn_writer(&path).context("cannot open profile file")?;
    let (anthropic_base, openai_base) = ServeConfig::bases_from_env();
    let cfg = ServeConfig {
        anthropic_base,
        openai_base,
        salt,
        prices: Prices::load(&dir),
        rows,
        local,
    };
    if let Some(local) = &cfg.local {
        tracing::info!(model = local.model(), url = %local.base(), "local model on");
    }
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    tracing::info!(%listen, profile = %path.display(), "beaver serving");
    axum::serve(listener, router(cfg))
        .await
        .context("server error")
}
