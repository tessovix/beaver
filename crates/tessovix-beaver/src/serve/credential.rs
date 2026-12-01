//! Sign-in rule: Beaver does not forward or accept a Claude subscription sign-in.

use axum::http::{HeaderMap, header};

use super::ANTHROPIC_DEFAULT;

/// Start of each Claude subscription (OAuth) token.
const SUBSCRIPTION_PREFIX: &[u8] = b"sk-ant-oat";
/// Start of each Anthropic API key.
const API_KEY_PREFIX: &[u8] = b"sk-ant-api";

/// Reply to a refused request. It holds no part of the request.
pub(super) const REFUSAL: &str = "Beaver does not accept a Claude subscription sign-in. \
     Use an Anthropic API key. To use Claude Code without Beaver, run \
     `beaver setup claude-code --remove`.";

/// True when the request must not leave Beaver. It reads each value of a repeated header.
pub(super) fn refuses(headers: &HeaderMap, anthropic_base: &str) -> bool {
    // Fail closed: the real Anthropic API gets a bearer token only if it is an API key.
    let to_anthropic =
        headers.contains_key("anthropic-version") && anthropic_base == ANTHROPIC_DEFAULT;
    let bearers = || {
        let values = headers.get_all(header::AUTHORIZATION).iter();
        values.map(|v| bearer(v.as_bytes()))
    };
    subscription(headers)
        || (to_anthropic && bearers().any(|t| !t.is_some_and(|t| t.starts_with(API_KEY_PREFIX))))
}

/// True when a credential header holds a subscription token. This rule applies to each request,
/// also when Beaver replaces the credential.
pub(super) fn subscription(headers: &HeaderMap) -> bool {
    // Each word of both headers: a client can send the token with no scheme or another scheme.
    let authorization = headers.get_all(header::AUTHORIZATION).iter();
    authorization
        .chain(headers.get_all("x-api-key"))
        .flat_map(|v| v.as_bytes().split(u8::is_ascii_whitespace))
        .any(|word| word.starts_with(SUBSCRIPTION_PREFIX))
}

/// The token of a `Bearer` value. The scheme name has no case.
pub(super) fn bearer(value: &[u8]) -> Option<&[u8]> {
    let value = value.trim_ascii();
    let end = value.iter().position(u8::is_ascii_whitespace)?;
    let (scheme, token) = value.split_at(end);
    scheme
        .eq_ignore_ascii_case(b"bearer")
        .then(|| token.trim_ascii())
}

#[cfg(test)]
mod tests;
