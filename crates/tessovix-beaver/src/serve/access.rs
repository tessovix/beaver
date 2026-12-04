//! Which requests can go out, the Beaver key of a request, and the saved provider that a request
//! with that key gets. No I/O, only the log of a refusal.

use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use super::credential::{self, bearer};
use super::{DROP_HEADERS, error_response};
use crate::providers::{ApiKind, Route, Snapshot, Upstream};

#[cfg(test)]
mod tests;

const PREFIX: &[u8] = b"beaver-";
/// The secret part of a Beaver key.
const SECRET_CHARS: usize = 64;
/// A client header with one of these words in its name can hold a credential or name an account.
const CREDENTIAL_WORDS: [&str; 7] = [
    "auth", "api-key", "apikey", "token", "secret", "cookie", "account",
];
/// Headers that tell some servers to use a different method.
const METHOD_OVERRIDES: [&str; 3] = [
    "x-http-method-override",
    "x-http-method",
    "x-method-override",
];
/// Client headers that name an account, with none of these words.
const ACCOUNT_HEADERS: [&str; 2] = ["openai-organization", "openai-project"];

const WRONG_KEY: &str = "The Beaver key is not correct. Make a new key on the Providers page of \
     Beaver.";
const OWN_ADDRESS: &str = "The selected provider has the address of this proxy. Change its base \
     address on the Providers page of Beaver.";

/// The status, the message, and the error type of a reply that refuses a request.
pub(super) type Refusal = (StatusCode, &'static str, &'static str);

/// Who sent the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Caller {
    /// No Beaver value: the request goes on with the key of the client.
    Client,
    /// The correct Beaver key.
    Beaver,
    /// A Beaver value that is not the key, or the key in a wrong place. Nothing goes out.
    Wrong,
}

/// A word of a credential header that starts as a Beaver key.
fn has_beaver_word(value: &[u8]) -> bool {
    value.split(u8::is_ascii_whitespace).any(|word| {
        word.get(..PREFIX.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(PREFIX))
    })
}

/// True if `value` holds the full form of a Beaver key at some place.
fn holds_key_form(value: &[u8]) -> bool {
    value.windows(PREFIX.len() + SECRET_CHARS).any(|part| {
        let (start, secret) = part.split_at(PREFIX.len());
        start.eq_ignore_ascii_case(PREFIX) && secret.iter().all(u8::is_ascii_hexdigit)
    })
}

/// Reads the Beaver key from `Authorization: Bearer` and `x-api-key`. `target` is the path and
/// the query. A forwarded header or the `Host` name is never a proof.
pub(super) fn caller(headers: &HeaderMap, target: &str, providers: &Snapshot) -> Caller {
    let mut found = false;
    for (name, value) in headers {
        let value = value.as_bytes();
        let (given, credential) = match name.as_str() {
            "authorization" => (bearer(value), true),
            "x-api-key" => (Some(value.trim_ascii()), true),
            "api-key" => (None, true),
            _ => (None, false),
        };
        if given.is_some_and(|given| providers.is_beaver_key(given)) {
            found = true;
        } else if (credential && has_beaver_word(value)) || holds_key_form(value) {
            return Caller::Wrong;
        }
    }
    if holds_key_form(target.as_bytes()) {
        Caller::Wrong
    } else if found {
        Caller::Beaver
    } else {
        Caller::Client
    }
}

/// Applies the sign-in rule, then the Beaver key rule. A refused request goes nowhere, and it
/// has no profile row.
pub(super) fn admit(
    headers: &HeaderMap,
    target: &str,
    providers: &Snapshot,
    anthropic_base: &str,
) -> Result<Caller, Refusal> {
    let caller = caller(headers, target, providers);
    // With a Beaver value, Beaver sends no credential of the client, so only the subscription
    // rule applies to the credentials.
    let refused = match caller {
        Caller::Client => credential::refuses(headers, anthropic_base),
        Caller::Beaver | Caller::Wrong => credential::subscription(headers),
    };
    if refused {
        tracing::warn!("refused a request: the sign-in is not accepted");
        let status = StatusCode::FORBIDDEN;
        return Err((status, credential::REFUSAL, "permission_error"));
    }
    if caller == Caller::Wrong {
        tracing::warn!("refused a request: the Beaver key is not correct");
        let status = StatusCode::UNAUTHORIZED;
        return Err((status, WRONG_KEY, "authentication_error"));
    }
    Ok(caller)
}

/// The reply of a refusal, in the OpenAI error format.
pub(super) fn reply((status, message, kind): Refusal) -> Response {
    error_response(status, message, kind)
}

/// The API of a path. A path of no API is a Messages path if the request has the version header
/// of Anthropic.
fn api_of(path: &str, headers: &HeaderMap) -> ApiKind {
    if path.starts_with("/v1/messages") {
        ApiKind::Messages
    } else if path.starts_with("/v1/responses") {
        ApiKind::Responses
    } else if path.starts_with("/v1/chat/completions") || !super::is_anthropic(headers) {
        ApiKind::Chat
    } else {
        ApiKind::Messages
    }
}

/// True for a path below `/v1` that cannot leave the base address of the provider.
fn stays_below_base(path: &str) -> bool {
    let dots = |segment: &str| {
        let segment = segment.to_ascii_lowercase().replace("%2e", ".");
        segment == "." || segment == ".."
    };
    (path == "/v1" || path.starts_with("/v1/"))
        && !path.contains('\\')
        && !path.split('/').any(dots)
}

/// The saved provider of a request with the Beaver key. `own_port` is the port of this proxy.
pub(super) fn upstream<'a>(
    providers: &'a Snapshot,
    path: &str,
    headers: &HeaderMap,
    own_port: u16,
) -> Result<&'a Upstream, Refusal> {
    let refuse = |status, message| Err((status, message, "invalid_request_error"));
    if !stays_below_base(path) {
        let message = "A saved provider serves only the paths below /v1.";
        return refuse(StatusCode::NOT_FOUND, message);
    }
    let message = match providers.route(api_of(path, headers)) {
        // The request would come back with no Beaver key, and the saved key would go to the
        // default provider.
        Route::Ready(upstream) if upstream.local_port == Some(own_port) => OWN_ADDRESS,
        Route::Ready(upstream) => return Ok(upstream),
        Route::NoProvider => {
            "No provider is selected for this API. Select one on the Providers page of Beaver."
        }
        Route::NoKey => {
            "The selected provider has no usable key. Add a key or turn one on at the Providers page \
             of Beaver."
        }
        Route::Unreadable => "Beaver cannot read the saved key. See the Providers page of Beaver.",
    };
    refuse(StatusCode::BAD_REQUEST, message)
}

/// The headers of the request that go to the provider.
pub(super) fn provider_headers(from: &HeaderMap) -> HeaderMap {
    from.iter()
        .filter(|(name, _)| {
            let n = name.as_str();
            !DROP_HEADERS.contains(&n) && n != "accept-encoding"
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// True for a header of the client that does not go to a saved provider.
fn is_client_credential(name: &str) -> bool {
    CREDENTIAL_WORDS.iter().any(|word| name.contains(word)) || ACCOUNT_HEADERS.contains(&name)
}

/// The headers for a saved provider: no credential of the client, and the saved key. A "free
/// only" key also sends no header that changes the method.
pub(super) fn saved_headers(from: &HeaderMap, upstream: &Upstream) -> HeaderMap {
    let mut headers: HeaderMap = provider_headers(from)
        .iter()
        .filter(|(name, _)| !is_client_credential(name.as_str()))
        .filter(|(name, _)| !(upstream.free_only && METHOD_OVERRIDES.contains(&name.as_str())))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let (name, value) = &upstream.auth;
    headers.insert(name.clone(), value.clone());
    headers
}
