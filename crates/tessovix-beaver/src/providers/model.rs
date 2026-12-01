//! The content of `providers.json`, and its limits.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::crypto::{self, Binding, MasterKey};
use super::{ProviderError, base_url, from_hex};

#[cfg(test)]
mod tests;

const VERSION: u32 = 1;
pub(super) const MAX_PROVIDERS: usize = 32;
pub(super) const MAX_KEYS: usize = 32;
const MAX_NAME_CHARS: usize = 64;
pub(super) const MAX_KEY_CHARS: usize = 512;
const MAX_ID_CHARS: usize = 64;
/// A shorter key shows none of its characters.
const MIN_CHARS_FOR_LAST4: usize = 12;
const NONCE_HEX_CHARS: usize = 24;
/// The authentication tag and the longest key, as hexadecimal text.
const MAX_CIPHERTEXT_CHARS: usize = (MAX_KEY_CHARS + 16) * 2;
const HASH_HEX_CHARS: usize = 64;

/// An API that the proxy serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKind {
    /// `/v1/chat/completions`, and each path of no other API.
    Chat,
    /// `/v1/messages`.
    Messages,
    /// `/v1/responses`.
    Responses,
}

/// The header that gives a provider the key on the Messages API.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MessagesAuth {
    /// `x-api-key`.
    #[default]
    XApiKey,
    /// `Authorization: Bearer`.
    Bearer,
}

/// The selected provider id of each API.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selected {
    /// For the chat completions API.
    pub chat: Option<String>,
    /// For the Messages API.
    pub messages: Option<String>,
    /// For the Responses API.
    pub responses: Option<String>,
}

impl Selected {
    /// The selected id of `api`.
    pub fn of(&self, api: ApiKind) -> Option<&str> {
        match api {
            ApiKind::Chat => self.chat.as_deref(),
            ApiKind::Messages => self.messages.as_deref(),
            ApiKind::Responses => self.responses.as_deref(),
        }
    }

    pub(super) fn slots(&mut self) -> [&mut Option<String>; 3] {
        [&mut self.chat, &mut self.messages, &mut self.responses]
    }
}

/// Why Beaver turned a key off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OffCause {
    /// The provider refused the key (401), and accepted a different key.
    Unauthorized,
    /// The provider said that it blocked the key (403).
    Blocked,
}

/// Why and when Beaver turned a key off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OffReason {
    /// The cause.
    pub cause: OffCause,
    /// The time (Unix milliseconds).
    pub at_ms: u64,
}

/// A saved key. Its `Debug` output shows no part of the key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedKey {
    /// Fixed id.
    pub id: String,
    /// The name that the user gave.
    pub name: String,
    /// The last 4 characters of a long key, else empty.
    pub last4: String,
    /// The nonce of the cipher, as hexadecimal text.
    pub nonce: String,
    /// The encrypted key, as hexadecimal text.
    pub ciphertext: String,
    /// Beaver uses the first enabled key.
    pub enabled: bool,
    /// With the Beaver key, Beaver accepts only a free model.
    #[serde(default)]
    pub free_only: bool,
    /// `Some` if Beaver turned the key off, until the user changes the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_reason: Option<OffReason>,
}

impl fmt::Debug for SavedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedKey")
            .field("id", &self.id)
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

/// A saved provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    /// Fixed id.
    pub id: String,
    /// The name that the user gave.
    pub name: String,
    /// The address without `/v1` and with no final `/`.
    pub base_url: String,
    /// How the Messages API gets the key.
    #[serde(default)]
    pub messages_auth: MessagesAuth,
    /// True if a coding agent can give a task and files to this provider.
    #[serde(default)]
    pub delegate: bool,
    /// True if the proxy can use the next key after a limit or a key error.
    #[serde(default)]
    pub rotate: bool,
    /// The keys, in the order of the user.
    pub keys: Vec<SavedKey>,
}

impl Provider {
    pub(super) fn binding<'a>(&'a self, key: &'a str) -> Binding<'a> {
        Binding {
            provider: &self.id,
            key,
            base_url: &self.base_url,
        }
    }

    /// The text of a saved key of this provider. `None` if the master key does not open it.
    pub(super) fn open(&self, key: &SavedKey, master: &MasterKey) -> Option<String> {
        crypto::open(master, self.binding(&key.id), &key.nonce, &key.ciphertext)
    }

    /// True if the master key opens this saved key.
    pub fn readable(&self, key: &SavedKey, master: &MasterKey) -> bool {
        self.open(key, master).is_some()
    }
}

/// The full file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderFile {
    /// Form of the file.
    pub version: u32,
    /// SHA-256 of the Beaver key, as hexadecimal text.
    pub beaver_key_sha256: Option<String>,
    /// The selected provider of each API.
    pub selected: Selected,
    /// The saved providers.
    pub providers: Vec<Provider>,
}

impl Default for ProviderFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            beaver_key_sha256: None,
            selected: Selected::default(),
            providers: Vec::new(),
        }
    }
}

/// A name with no space at its ends, inside the limit.
pub(super) fn checked_name(name: &str) -> Result<String, ProviderError> {
    let name = name.trim();
    let length = name.chars().count();
    if length == 0 || length > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(ProviderError::Name);
    }
    Ok(name.to_owned())
}

/// The last 4 characters of a key that has 12 characters or more.
pub(super) fn last4(key: &str) -> String {
    let long = key.len() >= MIN_CHARS_FOR_LAST4;
    let tail = long.then(|| key.get(key.len() - 4..)).flatten();
    tail.unwrap_or_default().to_owned()
}

fn is_hex(text: &str, max: usize) -> bool {
    text.len() <= max && from_hex(text).is_some()
}

impl ProviderFile {
    /// True if a provider has a saved key.
    pub fn has_keys(&self) -> bool {
        self.providers.iter().any(|p| !p.keys.is_empty())
    }

    /// The text of each saved key. `None` if the master key does not open one of them.
    pub(crate) fn key_texts(&self, master: &MasterKey) -> Option<Vec<String>> {
        let keys = self.providers.iter();
        keys.flat_map(|p| p.keys.iter().map(|key| p.open(key, master)))
            .collect()
    }

    /// Reads and checks the text of the file.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, ProviderError> {
        // The message of the parser can hold file content, so only the place stays.
        let file: Self = serde_json::from_slice(bytes).map_err(|e| ProviderError::Parse {
            line: e.line(),
            column: e.column(),
        })?;
        file.validate().map_err(ProviderError::Invalid)?;
        Ok(file)
    }

    fn validate(&self) -> Result<(), &'static str> {
        let rule = |ok: bool, text: &'static str| if ok { Ok(()) } else { Err(text) };
        rule(self.version == VERSION, "unknown version")?;
        let hash = self.beaver_key_sha256.as_deref();
        rule(
            hash.is_none_or(|h| h.len() == HASH_HEX_CHARS && is_hex(h, HASH_HEX_CHARS)),
            "wrong hash of the Beaver key",
        )?;
        rule(self.providers.len() <= MAX_PROVIDERS, "too many providers")?;
        let mut ids = HashSet::new();
        let mut new_id = |id: &str| {
            let ok = !id.is_empty() && id.len() <= MAX_ID_CHARS && ids.insert(id.to_owned());
            rule(ok, "wrong or repeated id")
        };
        let name = |n: &str| rule(checked_name(n).is_ok_and(|c| c == n), "wrong name");
        for provider in &self.providers {
            new_id(&provider.id)?;
            name(&provider.name)?;
            let url = base_url(&provider.base_url);
            rule(
                url.is_ok_and(|url| url == provider.base_url),
                "wrong base address",
            )?;
            rule(provider.keys.len() <= MAX_KEYS, "too many keys")?;
            for key in &provider.keys {
                new_id(&key.id)?;
                name(&key.name)?;
                let tail = key.last4.is_empty()
                    || (key.last4.len() == 4 && key.last4.bytes().all(|b| b.is_ascii_graphic()));
                rule(tail, "wrong last characters")?;
                rule(
                    key.nonce.len() == NONCE_HEX_CHARS && is_hex(&key.nonce, NONCE_HEX_CHARS),
                    "wrong nonce",
                )?;
                rule(
                    is_hex(&key.ciphertext, MAX_CIPHERTEXT_CHARS),
                    "wrong ciphertext",
                )?;
            }
        }
        let mut selected = [ApiKind::Chat, ApiKind::Messages, ApiKind::Responses]
            .into_iter()
            .filter_map(|api| self.selected.of(api));
        rule(
            selected.all(|id| self.providers.iter().any(|p| p.id == id)),
            "a selected provider does not exist",
        )
    }
}
