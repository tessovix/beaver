#![allow(clippy::unwrap_used, reason = "test code")]

use axum::http::{HeaderMap, HeaderName, HeaderValue};
use sha2::{Digest as _, Sha256};

use super::{Caller, api_of, caller, stays_below_base};
use crate::providers::{ApiKind, ProviderFile, Snapshot};

/// An invented Beaver key, and a second one that is not saved.
fn keys() -> (String, String) {
    (
        format!("beaver-{}", "1a".repeat(32)),
        format!("beaver-{}", "2b".repeat(32)),
    )
}

fn snapshot(key: &str) -> Snapshot {
    let hash = Sha256::digest(key.as_bytes());
    let file = ProviderFile {
        beaver_key_sha256: Some(hash.iter().map(|b| format!("{b:02x}")).collect()),
        ..ProviderFile::default()
    };
    Snapshot::build(&file, None)
}

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        let value = HeaderValue::from_str(value).unwrap();
        map.append(HeaderName::from_static(name), value);
    }
    map
}

#[test]
fn the_key_is_accepted_as_a_bearer_and_as_x_api_key() {
    let (key, _) = keys();
    let saved = snapshot(&key);
    let bearer = format!("Bearer {key}");
    let lower = format!("bearer   {key}");
    for pairs in [
        vec![("authorization", bearer.as_str())],
        vec![("authorization", lower.as_str())],
        vec![("x-api-key", key.as_str())],
        vec![
            ("authorization", bearer.as_str()),
            ("x-api-key", key.as_str()),
        ],
        // The client key is replaced.
        vec![
            ("x-api-key", key.as_str()),
            ("authorization", "Bearer sk-x"),
        ],
    ] {
        let found = caller(&headers(&pairs), "/v1/messages", &saved);
        assert_eq!(found, Caller::Beaver, "{pairs:?}");
    }
}

#[test]
fn a_wrong_old_or_misplaced_beaver_value_is_wrong() {
    let (key, old) = keys();
    let saved = snapshot(&key);
    let none = Snapshot::default();
    let old_bearer = format!("Bearer {old}");
    let bearer = format!("Bearer {key}");
    let basic = format!("Basic {key}");
    let comma = format!("Bearer sk-x,{key}");
    let cookie = format!("a={key}");
    let query = format!("/v1/models?key={key}");
    let cases: [&[(&'static str, &str)]; 12] = [
        &[("authorization", &old_bearer)],
        &[("x-api-key", &old)],
        &[("authorization", "Bearer beaver-")],
        &[("x-api-key", "BEAVER-short")],
        &[("authorization", &basic)],
        &[("authorization", &key)],
        &[("authorization", &comma)],
        &[("api-key", &key)],
        &[("cookie", &cookie)],
        &[("x-other", &key)],
        &[("authorization", &bearer), ("x-api-key", &old)],
        &[("x-api-key", &key), ("authorization", &old_bearer)],
    ];
    for pairs in cases {
        let found = caller(&headers(pairs), "/v1/messages", &saved);
        assert_eq!(found, Caller::Wrong, "{pairs:?}");
    }
    assert_eq!(caller(&HeaderMap::new(), &query, &saved), Caller::Wrong);
    // With no saved Beaver key, each Beaver value is wrong.
    let found = caller(&headers(&[("authorization", &bearer)]), "/v1/x", &none);
    assert_eq!(found, Caller::Wrong);
}

#[test]
fn a_request_with_no_beaver_value_is_of_the_client() {
    let (key, _) = keys();
    for pairs in [
        vec![],
        vec![("authorization", "Bearer sk-x")],
        vec![("x-api-key", "sk-x")],
        vec![("user-agent", "beaver-test/1.0")],
        vec![("x-forwarded-for", "127.0.0.1"), ("host", "localhost")],
    ] {
        let found = caller(&headers(&pairs), "/v1/messages", &snapshot(&key));
        assert_eq!(found, Caller::Client, "{pairs:?}");
    }
}

#[test]
fn the_path_selects_the_api() {
    let plain = HeaderMap::new();
    let anthropic = headers(&[("anthropic-version", "2023-06-01")]);
    for (path, api) in [
        ("/v1/messages", ApiKind::Messages),
        ("/v1/messages/count_tokens", ApiKind::Messages),
        ("/v1/responses", ApiKind::Responses),
        ("/v1/responses/input_tokens", ApiKind::Responses),
        ("/v1/chat/completions", ApiKind::Chat),
    ] {
        assert_eq!(api_of(path, &plain), api, "{path}");
        assert_eq!(api_of(path, &anthropic), api, "{path}");
    }
    assert_eq!(api_of("/v1/models", &plain), ApiKind::Chat);
    assert_eq!(api_of("/v1/models", &anthropic), ApiKind::Messages);
}

#[test]
fn only_a_path_below_v1_goes_to_a_saved_provider() {
    for path in ["/v1", "/v1/", "/v1/models", "/v1/files/a.b", "/v1/..."] {
        assert!(stays_below_base(path), "{path}");
    }
    for path in [
        "/",
        "/v2/models",
        "/v1x",
        "/api/v1/models",
        "/v1/..",
        "/v1/../admin",
        "/v1/./models",
        "/v1/%2e%2E/admin",
        "/v1/.%2e/admin",
        "/v1/..\\admin",
    ] {
        assert!(!stays_below_base(path), "{path}");
    }
}
