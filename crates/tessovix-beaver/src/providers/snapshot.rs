//! What the proxy holds in memory: the hash of the Beaver key, and the ready upstream of each
//! API. Pure: no I/O.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use axum::http::{HeaderName, HeaderValue, header};
use reqwest::Url;

use super::crypto::{self, MasterKey};
use super::{ApiKind, MessagesAuth, Provider, ProviderFile, SavedKey, from_hex};
use crate::models::{Cache, ModelList};
use crate::price::Seller;

#[cfg(test)]
mod tests;

/// Where a request with the Beaver key goes, and the saved key that it gets.
#[derive(Debug)]
pub struct Upstream {
    /// Provider id.
    pub provider: String,
    /// The base address of the provider.
    pub base: String,
    /// The authentication header and its value. The value is marked as sensitive, so its
    /// `Debug` output shows no key.
    pub auth: (HeaderName, HeaderValue),
    /// The seller at the base address.
    pub seller: Option<&'static Seller>,
    /// True for an `http` loopback address: the request uses no system proxy.
    pub direct: bool,
    /// The port of an address on this machine (loopback, or all addresses).
    pub local_port: Option<u16>,
    /// True if the key accepts only free models.
    pub free_only: bool,
    /// The last good model list of this address.
    pub list: Option<Arc<ModelList>>,
    /// With rotation, the keys that a request can use, in order. The first one is in `auth`.
    /// Empty with no rotation.
    pub keys: Vec<Candidate>,
}

impl Upstream {
    /// `host:port` of the base address if its host is this machine, else `None`.
    pub fn local_host_and_port(&self) -> Option<String> {
        let port = self.local_port?;
        let url = Url::parse(&self.base).ok()?;
        Some(format!("{}:{port}", url.host_str()?))
    }
}

/// One key that a request with rotation can use. Its `Debug` output shows only the id.
pub struct Candidate {
    /// Key id.
    pub id: String,
    /// The encrypted key as the file has it. It shows if the key changed.
    pub ciphertext: String,
    /// The value of the authentication header, marked as sensitive.
    pub auth: HeaderValue,
}

impl fmt::Debug for Candidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Candidate")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// The state of one API.
#[derive(Debug, Default)]
pub enum Route {
    /// No provider is selected.
    #[default]
    NoProvider,
    /// The selected provider has no enabled key.
    NoKey,
    /// The master key does not open the first enabled key.
    Unreadable,
    /// A request can go out.
    Ready(Upstream),
}

/// The default value has no Beaver key and no provider.
#[derive(Debug, Default)]
pub struct Snapshot {
    beaver: Option<Vec<u8>>,
    chat: Route,
    messages: Route,
    responses: Route,
}

impl Snapshot {
    /// Decrypts the keys that the proxy can use.
    pub fn build(file: &ProviderFile, master: Option<&MasterKey>) -> Self {
        let route = |api| route(file, api, master);
        Self {
            beaver: file.beaver_key_sha256.as_deref().and_then(from_hex),
            chat: route(ApiKind::Chat),
            messages: route(ApiKind::Messages),
            responses: route(ApiKind::Responses),
        }
    }

    /// Gives each route the good model list of its provider and address.
    pub fn with_models(mut self, cache: &Cache) -> Self {
        for route in [&mut self.chat, &mut self.messages, &mut self.responses] {
            if let Route::Ready(upstream) = route {
                let list = cache.list(&upstream.provider, &upstream.base);
                let good = list.filter(|list| list.fetched_ms.is_some());
                upstream.list = good.map(|list| Arc::new(list.clone()));
            }
        }
        self
    }

    /// The state of one provider for `api`, with its first usable key.
    pub fn route_of(provider: &Provider, api: ApiKind, master: Option<&MasterKey>) -> Route {
        // This function does not try a next key.
        let Some(key) = provider.usable_keys().next() else {
            return Route::NoKey;
        };
        ready(provider, api, key, master).map_or(Route::Unreadable, Route::Ready)
    }

    /// True if `given` is the Beaver key.
    pub fn is_beaver_key(&self, given: &[u8]) -> bool {
        let saved = self.beaver.as_deref();
        saved.is_some_and(|saved| crypto::matches_hash(saved, given))
    }

    /// The state of `api`.
    pub fn route(&self, api: ApiKind) -> &Route {
        match api {
            ApiKind::Chat => &self.chat,
            ApiKind::Messages => &self.messages,
            ApiKind::Responses => &self.responses,
        }
    }
}

fn route(file: &ProviderFile, api: ApiKind, master: Option<&MasterKey>) -> Route {
    let selected = file.selected.of(api);
    file.providers
        .iter()
        .find(|p| Some(p.id.as_str()) == selected)
        .map_or(Route::NoProvider, |provider| {
            if provider.rotate {
                rotating(provider, api, master)
            } else {
                Snapshot::route_of(provider, api, master)
            }
        })
}

impl Provider {
    /// The keys that Beaver can use, in order: the enabled keys with the "free only" value of
    /// the first key. The first key is the first one that is enabled, or that Beaver turned
    /// off. So a key that Beaver turns off never moves a request between a free key and a paid
    /// key.
    pub(crate) fn usable_keys(&self) -> impl Iterator<Item = &SavedKey> {
        let keys = self.keys.iter();
        let mut decides = keys.filter(|k| k.enabled || k.off_reason.is_some());
        let free_only = decides.next().map(|key| key.free_only);
        let enabled = self.keys.iter().filter(|k| k.enabled);
        enabled.filter(move |k| Some(k.free_only) == free_only)
    }
}

/// The state of a provider with rotation: each usable key that the master key opens.
fn rotating(provider: &Provider, api: ApiKind, master: Option<&MasterKey>) -> Route {
    let mut usable = provider.usable_keys().peekable();
    if usable.peek().is_none() {
        return Route::NoKey;
    }
    let mut first: Option<Upstream> = None;
    let mut keys = Vec::new();
    for key in usable {
        if let Some(upstream) = ready(provider, api, key, master) {
            keys.push(Candidate {
                id: key.id.clone(),
                ciphertext: key.ciphertext.clone(),
                auth: upstream.auth.1.clone(),
            });
            first.get_or_insert(upstream);
        }
    }
    first.map_or(Route::Unreadable, |first| {
        Route::Ready(Upstream { keys, ..first })
    })
}

/// The upstream of one saved key. `None` if the master key does not open it.
fn ready(
    provider: &Provider,
    api: ApiKind,
    key: &SavedKey,
    master: Option<&MasterKey>,
) -> Option<Upstream> {
    let text = provider.open(key, master?)?;
    upstream(provider, api, &text, key.free_only)
}

fn upstream(provider: &Provider, api: ApiKind, key: &str, free_only: bool) -> Option<Upstream> {
    let x_api_key = api == ApiKind::Messages && provider.messages_auth == MessagesAuth::XApiKey;
    let (name, text) = if x_api_key {
        (HeaderName::from_static("x-api-key"), key.to_owned())
    } else {
        (header::AUTHORIZATION, format!("Bearer {key}"))
    };
    let mut value = HeaderValue::from_str(&text).ok()?;
    value.set_sensitive(true);
    Some(Upstream {
        provider: provider.id.clone(),
        base: provider.base_url.clone(),
        auth: (name, value),
        seller: Seller::from_base_url(&provider.base_url),
        direct: provider.base_url.starts_with("http://"),
        local_port: local_port(&provider.base_url),
        free_only,
        list: None,
        keys: Vec::new(),
    })
}

/// The port of `base` if its host is this machine.
fn local_port(base: &str) -> Option<u16> {
    let url = Url::parse(base).ok()?;
    let host = url.host_str()?;
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let here = match bare.parse::<IpAddr>() {
        Ok(ip) => {
            let ip = ip.to_canonical();
            ip.is_loopback() || ip.is_unspecified()
        }
        Err(_) => {
            let name = bare.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost")
        }
    };
    here.then(|| url.port_or_known_default()).flatten()
}
