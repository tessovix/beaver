//! The changes that the user can make. Pure: no I/O.

use serde::Deserialize;
use uuid::Uuid;

use super::crypto::{self, BEAVER_PREFIX, MasterKey};
use super::model::{MAX_KEY_CHARS, MAX_KEYS, MAX_PROVIDERS, checked_name, last4};
use super::{ApiKind, MessagesAuth, Provider, ProviderError, ProviderFile, SavedKey, base_url};

#[cfg(test)]
mod tests;

/// Start of each Claude subscription (OAuth) token.
const SUBSCRIPTION_PREFIX: &str = "sk-ant-oat";

/// One change of the provider file. It has no `Debug`, because a change can hold a key.
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    /// A new provider with no key.
    AddProvider {
        /// Name.
        name: String,
        /// Base address.
        base_url: String,
        /// How the Messages API gets the key.
        #[serde(default)]
        messages_auth: MessagesAuth,
    },
    /// New values of a provider. A new base address removes its keys.
    UpdateProvider {
        /// Provider id.
        id: String,
        /// Name.
        name: String,
        /// Base address.
        base_url: String,
        /// How the Messages API gets the key.
        messages_auth: MessagesAuth,
    },
    /// Removes a provider and its keys.
    RemoveProvider {
        /// Provider id.
        id: String,
    },
    /// Saves a key. It is enabled.
    AddKey {
        /// Provider id.
        provider: String,
        /// Name of the key.
        name: String,
        /// The key.
        key: String,
    },
    /// Names, enables, or disables a key, and sets "free only".
    UpdateKey {
        /// Provider id.
        provider: String,
        /// Key id.
        key_id: String,
        /// Name of the key.
        name: String,
        /// True if Beaver can use the key.
        enabled: bool,
        /// True if Beaver accepts only free models. `None`: no change.
        #[serde(default)]
        free_only: Option<bool>,
    },
    /// Removes a key.
    RemoveKey {
        /// Provider id.
        provider: String,
        /// Key id.
        key_id: String,
    },
    /// Selects the provider of an API, or none.
    Select {
        /// The API.
        api: ApiKind,
        /// Provider id.
        provider: Option<String>,
    },
}

impl Change {
    /// A removal stays possible when the master key is missing or wrong.
    pub(super) fn is_removal(&self) -> bool {
        matches!(self, Self::RemoveProvider { .. } | Self::RemoveKey { .. })
    }

    pub(super) fn needs_master(&self) -> bool {
        matches!(self, Self::AddKey { .. })
    }
}

/// Checks the text of a new key.
fn check_key(key: &str) -> Result<(), ProviderError> {
    let visible = key.bytes().all(|b| b.is_ascii_graphic());
    if key.is_empty() || key.len() > MAX_KEY_CHARS || !visible {
        return Err(ProviderError::KeyText);
    }
    let starts = |prefix: &str| {
        key.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    if starts(SUBSCRIPTION_PREFIX) || starts(BEAVER_PREFIX) {
        return Err(ProviderError::KeyRefused);
    }
    Ok(())
}

fn new_id() -> String {
    Uuid::new_v4().simple().to_string()
}

fn find<'a>(file: &'a mut ProviderFile, id: &str) -> Result<&'a mut Provider, ProviderError> {
    let found = file.providers.iter_mut().find(|p| p.id == id);
    found.ok_or(ProviderError::NotFound)
}

fn key_index(provider: &Provider, id: &str) -> Result<usize, ProviderError> {
    let found = provider.keys.iter().position(|k| k.id == id);
    found.ok_or(ProviderError::NotFound)
}

/// Makes `change` in `file`. A new key needs `master`. On an error, `file` does not change.
pub(super) fn apply(
    file: &mut ProviderFile,
    change: Change,
    master: Option<&MasterKey>,
) -> Result<(), ProviderError> {
    match change {
        Change::AddProvider {
            name,
            base_url: url,
            messages_auth,
        } => {
            if file.providers.len() >= MAX_PROVIDERS {
                return Err(ProviderError::ProviderLimit);
            }
            let provider = Provider {
                id: new_id(),
                name: checked_name(&name)?,
                base_url: base_url(&url)?,
                messages_auth,
                keys: Vec::new(),
            };
            file.providers.push(provider);
        }
        Change::UpdateProvider {
            id,
            name,
            base_url: url,
            messages_auth,
        } => {
            let (name, url) = (checked_name(&name)?, base_url(&url)?);
            let provider = find(file, &id)?;
            // A saved key goes only to the address that the user gave it for.
            if provider.base_url != url {
                provider.keys.clear();
                provider.base_url = url;
            }
            provider.name = name;
            provider.messages_auth = messages_auth;
        }
        Change::RemoveProvider { id } => {
            find(file, &id)?;
            file.providers.retain(|p| p.id != id);
            for slot in file.selected.slots() {
                if slot.as_deref() == Some(id.as_str()) {
                    *slot = None;
                }
            }
        }
        Change::AddKey {
            provider,
            name,
            key,
        } => {
            check_key(&key)?;
            let name = checked_name(&name)?;
            let provider = find(file, &provider)?;
            if provider.keys.len() >= MAX_KEYS {
                return Err(ProviderError::KeyLimit);
            }
            let master = master.ok_or(ProviderError::MasterMissing)?;
            let id = new_id();
            let (nonce, ciphertext) = crypto::seal(master, provider.binding(&id), &key)?;
            provider.keys.push(SavedKey {
                id,
                name,
                last4: last4(&key),
                nonce,
                ciphertext,
                enabled: true,
                free_only: false,
            });
        }
        Change::UpdateKey {
            provider,
            key_id,
            name,
            enabled,
            free_only,
        } => {
            let name = checked_name(&name)?;
            let provider = find(file, &provider)?;
            let index = key_index(provider, &key_id)?;
            let key = &mut provider.keys[index];
            key.name = name;
            key.enabled = enabled;
            key.free_only = free_only.unwrap_or(key.free_only);
        }
        Change::RemoveKey { provider, key_id } => {
            let provider = find(file, &provider)?;
            let index = key_index(provider, &key_id)?;
            provider.keys.remove(index);
        }
        Change::Select { api, provider } => {
            if let Some(id) = &provider {
                find(file, id)?;
            }
            let [chat, messages, responses] = file.selected.slots();
            *match api {
                ApiKind::Chat => chat,
                ApiKind::Messages => messages,
                ApiKind::Responses => responses,
            } = provider;
        }
    }
    Ok(())
}
