//! The changes that the user can make. Pure: no I/O.

use serde::Deserialize;
use uuid::Uuid;

use super::crypto::{self, BEAVER_PREFIX, MasterKey};
use super::model::{MAX_KEY_CHARS, MAX_KEYS, MAX_PROVIDERS, checked_name, last4};
use super::{
    ApiKind, MessagesAuth, OffReason, Provider, ProviderError, ProviderFile, SavedKey, base_url,
};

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
    /// New values of a provider. A new base address removes its keys, and turns delegation
    /// and rotation off.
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
    /// Turns delegation to a provider on or off.
    SetDelegate {
        /// Provider id.
        id: String,
        /// True if a coding agent can give tasks to the provider.
        delegate: bool,
    },
    /// Turns the rotation of the keys of a provider on or off.
    SetRotate {
        /// Provider id.
        id: String,
        /// True if the proxy can use the next key after a limit or a key error.
        rotate: bool,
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
    /// Names, enables, or disables a key, and sets "free only". It clears the reason of a
    /// key that Beaver turned off.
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
    /// A removal stays possible when the master key is missing or wrong. So does the end of a
    /// consent.
    pub(super) fn is_removal(&self) -> bool {
        matches!(
            self,
            Self::RemoveProvider { .. }
                | Self::RemoveKey { .. }
                | Self::SetDelegate {
                    delegate: false,
                    ..
                }
                | Self::SetRotate { rotate: false, .. }
        )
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

/// Turns off a key that the proxy cannot use. False, and no change, if the key is gone or its
/// ciphertext is not `ciphertext`.
pub(super) fn turn_off(
    file: &mut ProviderFile,
    provider: &str,
    key_id: &str,
    ciphertext: &str,
    reason: OffReason,
) -> bool {
    let keys = file.providers.iter_mut().filter(|p| p.id == provider);
    let found = keys
        .flat_map(|p| p.keys.iter_mut())
        .find(|key| key.id == key_id && key.ciphertext == ciphertext);
    found
        .map(|key| {
            key.enabled = false;
            key.off_reason = Some(reason);
        })
        .is_some()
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
                delegate: false,
                rotate: false,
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
                provider.delegate = false;
                provider.rotate = false;
                provider.base_url = url;
            }
            provider.name = name;
            provider.messages_auth = messages_auth;
        }
        Change::SetDelegate { id, delegate } => find(file, &id)?.delegate = delegate,
        Change::SetRotate { id, rotate } => find(file, &id)?.rotate = rotate,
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
                off_reason: None,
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
            key.off_reason = None;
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
