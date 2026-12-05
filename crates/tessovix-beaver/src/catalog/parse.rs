//! Checks and reads a reply of the catalog service. The signature is checked first. The content
//! is still untrusted input. Pure: no I/O.

use std::collections::BTreeMap;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use super::{Catalog, Limits, MAX_BODY_BYTES, Model};
use crate::models::is_id;

#[cfg(test)]
mod tests;

const MAX_SIGNATURE_CHARS: usize = 128;
/// A catalog with more entries is refused.
const MAX_MODELS: usize = 5000;
const MAX_ID_BYTES: usize = 200;
const MAX_TEXT_CHARS: usize = 100;
const MAX_VERSION_BYTES: usize = 40;
const MAX_BUILD_ID_BYTES: usize = 12;
/// No older catalog is accepted.
const FLOOR: &str = "2026.06.07";

/// Why Beaver refuses a catalog. No message holds text of the service.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum CatalogError {
    /// The body is over the limit.
    #[error("the catalog is larger than 4 MiB")]
    TooLarge,
    /// The reply has no single signature header.
    #[error("the catalog has no signature")]
    NoSignature,
    /// The signature does not fit the body and the key.
    #[error("the signature of the catalog is not valid")]
    BadSignature,
    /// The body is not a catalog with a chat model.
    #[error("the reply is not a catalog")]
    NotACatalog,
    /// The catalog has too many entries.
    #[error("the catalog has more than 5000 models")]
    TooManyModels,
    /// The version is older than the saved version, or older than the oldest permitted one.
    #[error("the catalog version is too old")]
    Old,
}

/// The catalog of `body`, if `signature` (standard base64) of the key `key` fits the body.
/// `saved` is the version of the saved catalog: an older one is refused.
pub fn accept(
    body: &[u8],
    signature: Option<&str>,
    key: &[u8],
    saved: Option<&str>,
) -> Result<Catalog, CatalogError> {
    if body.len() > MAX_BODY_BYTES {
        return Err(CatalogError::TooLarge);
    }
    let signature = signature.ok_or(CatalogError::NoSignature)?;
    if signature.len() > MAX_SIGNATURE_CHARS {
        return Err(CatalogError::BadSignature);
    }
    let signature = STANDARD
        .decode(signature)
        .map_err(|_| CatalogError::BadSignature)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(body, &signature)
        .map_err(|_| CatalogError::BadSignature)?;
    let reply: Value = serde_json::from_slice(body).map_err(|_| CatalogError::NotACatalog)?;
    let text = |name: &str| reply.get(name).and_then(Value::as_str);
    let version = text("version").ok_or(CatalogError::NotACatalog)?;
    let new = numbers(version).ok_or(CatalogError::NotACatalog)?;
    let oldest = [Some(FLOOR), saved].into_iter().flatten();
    if oldest.filter_map(numbers).any(|old| new < old) {
        return Err(CatalogError::Old);
    }
    let tier = text("tier").ok_or(CatalogError::NotACatalog)?;
    let entries = reply.get("models").and_then(Value::as_array);
    let entries = entries.ok_or(CatalogError::NotACatalog)?;
    if entries.len() > MAX_MODELS {
        return Err(CatalogError::TooManyModels);
    }
    Ok(Catalog {
        version: version.to_owned(),
        tier: clean(tier),
        platforms: platforms(entries).ok_or(CatalogError::NotACatalog)?,
    })
}

/// The date numbers of a version like `2026.12.04.516bad`: year, month, and day. The optional last
/// part is a build id of letters and digits. It has no order, so it does not count.
fn numbers(version: &str) -> Option<Vec<u64>> {
    if version.len() > MAX_VERSION_BYTES {
        return None;
    }
    let number = |part: &str| {
        let digits = part.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| part.parse().ok()).flatten()
    };
    let mut parts = version.split('.');
    let date = parts.by_ref().take(3).map(number).collect::<Option<_>>();
    let build = parts.next();
    let is_build = |id: &str| {
        (1..=MAX_BUILD_ID_BYTES).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    let build_is_valid = build.is_none_or(is_build) && parts.next().is_none();
    date.filter(|_| build_is_valid)
}

/// The enabled chat models by platform. The first entry of an id counts. `None` if there is no
/// such model.
fn platforms(entries: &[Value]) -> Option<BTreeMap<String, Vec<Model>>> {
    let mut found: BTreeMap<&str, BTreeMap<String, Model>> = BTreeMap::new();
    for entry in entries {
        let platform = entry.get("platform").and_then(Value::as_str);
        let Some(platform) = platform.filter(|id| is_id(id)) else {
            continue;
        };
        if let Some(model) = model(entry) {
            let list = found.entry(platform).or_default();
            list.entry(model.id.clone()).or_insert(model);
        }
    }
    let lists = found
        .into_iter()
        .map(|(id, list)| (id.to_owned(), list.into_values().collect()));
    let lists: BTreeMap<_, _> = lists.collect();
    (!lists.is_empty()).then_some(lists)
}

/// A model of an entry that is enabled, is a text chat model, and has a usable id.
fn model(entry: &Value) -> Option<Model> {
    let enabled = entry.get("enabled") == Some(&Value::Bool(true));
    // Only an entry with no modality is a text chat model.
    let chat = entry.get("modality").is_none_or(Value::is_null);
    let id = entry.get("modelId").and_then(Value::as_str);
    let id = id.filter(|id| enabled && chat && is_model_id(id))?;
    let name = entry.get("displayName").and_then(Value::as_str);
    let name = name.map(clean).filter(|name| !name.is_empty());
    let limit = |name: &str| entry.get("limits")?.get(name)?.as_u64();
    Some(Model {
        id: id.to_owned(),
        name: name.unwrap_or_else(|| clean(id)),
        context: entry.get("contextWindow").and_then(Value::as_u64),
        limits: Limits {
            rpm: limit("rpm"),
            rpd: limit("rpd"),
            tpm: limit("tpm"),
            tpd: limit("tpd"),
        },
        tools: entry.get("supportsTools") == Some(&Value::Bool(true)),
    })
}

/// Visible ASCII characters, and spaces inside: some providers use a space in a model id.
fn is_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id.trim() == id
        && id.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
}

/// Text with no control character and no invisible mark that changes the order or hides text,
/// cut at the length limit.
fn clean(text: &str) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
    };
    let visible = text.chars().filter(|c| !c.is_control() && !hidden(*c));
    let cut: String = visible.take(MAX_TEXT_CHARS).collect();
    cut.trim().to_owned()
}
