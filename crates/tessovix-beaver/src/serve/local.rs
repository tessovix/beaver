//! Local backend: a request that names the local model goes to the user's own engine.

use axum::http::{HeaderMap, Method, header};

/// Headers that the local engine gets. No credential is in this list.
const LOCAL_HEADERS: [header::HeaderName; 2] = [header::CONTENT_TYPE, header::ACCEPT];

/// Routes that the engine has. Each one takes a body that names a model.
const ENGINE_PATHS: [&str; 5] = [
    "/v1/chat/completions",
    "/v1/messages",
    "/v1/messages/count_tokens",
    "/v1/responses",
    "/v1/responses/input_tokens",
];

/// An engine of the user (chat completions, Messages, and Responses APIs), and the one model
/// name it serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalBackend {
    base: String,
    model: String,
}

/// Why a local backend setting is not valid.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LocalBackendError {
    /// The address has no `http://` or `https://` at the start.
    #[error("the local engine address must start with http:// or https://")]
    Address,
    /// The model name is empty.
    #[error("the local model name is empty")]
    Model,
}

impl LocalBackend {
    /// Checks the address of the engine (without `/v1`) and the model name.
    pub fn new(base: &str, model: &str) -> Result<Self, LocalBackendError> {
        let base = base.trim().trim_end_matches('/');
        let base = base.strip_suffix("/v1").unwrap_or(base);
        let host = base
            .strip_prefix("http://")
            .or_else(|| base.strip_prefix("https://"));
        if host.is_none_or(str::is_empty) {
            return Err(LocalBackendError::Address);
        }
        let model = model.trim();
        if model.is_empty() {
            return Err(LocalBackendError::Model);
        }
        Ok(Self {
            base: base.to_owned(),
            model: model.to_owned(),
        })
    }

    /// The backend of the two settings; `None` unless both are present.
    pub fn from_settings(
        base: Option<String>,
        model: Option<String>,
    ) -> Result<Option<Self>, LocalBackendError> {
        base.zip(model)
            .map(|(base, model)| Self::new(&base, &model))
            .transpose()
    }

    /// The model name that this backend serves.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The address of the engine, without `/v1`.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The engine address for a request; `None` when the request goes to the provider.
    pub(super) fn target(&self, method: &Method, path: &str, model: &str) -> Option<String> {
        let stays = method == Method::POST && model == self.model && ENGINE_PATHS.contains(&path);
        stays.then(|| format!("{}{path}", self.base))
    }

    /// The headers of the request that go to the engine.
    pub(super) fn headers(from: &HeaderMap) -> HeaderMap {
        LOCAL_HEADERS
            .iter()
            .filter_map(|name| Some((name.clone(), from.get(name)?.clone())))
            .collect()
    }
}
