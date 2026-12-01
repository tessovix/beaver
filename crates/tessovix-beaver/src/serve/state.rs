//! The shared state of the proxy and its HTTP clients.

use std::sync::Arc;
use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, ClientBuilder};

use super::ServeConfig;
use super::rotate::Keeper;
use crate::price::Seller;
use crate::providers::Upstream;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct Inner {
    pub(super) cfg: ServeConfig,
    http: Client,
    /// For an `http` loopback provider: no system proxy sees the saved key.
    direct: Client,
    /// The seller at `anthropic_base`.
    pub(super) anthropic_seller: Option<&'static Seller>,
    /// The seller at `openai_base`.
    pub(super) openai_seller: Option<&'static Seller>,
    /// The pauses of the keys of a provider with rotation.
    pub(super) keeper: Arc<Keeper>,
}

pub(super) type AppState = Arc<Inner>;

impl Inner {
    /// The client for a request to a saved provider, or to a different upstream.
    pub(super) fn client(&self, saved: Option<&Upstream>) -> &Client {
        if saved.is_some_and(|upstream| upstream.direct) {
            &self.direct
        } else {
            &self.http
        }
    }
}

/// No client follows a redirect: it would send `x-api-key` to another host.
pub(crate) fn builder() -> ClientBuilder {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(Policy::none())
}

pub(super) fn state(cfg: ServeConfig) -> Result<AppState, reqwest::Error> {
    Ok(Arc::new(Inner {
        http: builder().build()?,
        direct: builder().no_proxy().build()?,
        anthropic_seller: Seller::from_base_url(&cfg.anthropic_base),
        openai_seller: Seller::from_base_url(&cfg.openai_base),
        keeper: Keeper::new(cfg.key_store.clone()),
        cfg,
    }))
}
