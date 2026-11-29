use axum::http::{HeaderMap, HeaderName, HeaderValue};

use super::super::ANTHROPIC_DEFAULT;
use super::refuses;

const OTHER_BASE: &str = "http://127.0.0.1:9";
const BASES: [&str; 2] = [ANTHROPIC_DEFAULT, OTHER_BASE];
const VERSION: (&str, &str) = ("anthropic-version", "2023-06-01");

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.append(
            HeaderName::from_static(name),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    map
}

#[test]
fn subscription_token_is_refused_on_any_base_and_route() {
    for pair in [
        ("authorization", "Bearer sk-ant-oat01-x"),
        ("authorization", "bearer sk-ant-oat01-x"),
        ("authorization", "BEARER   sk-ant-oat01-x"),
        ("authorization", "Bearer\tsk-ant-oat01-x"),
        ("x-api-key", "sk-ant-oat01-x"),
        ("authorization", "sk-ant-oat01-x"),
        ("authorization", "Token sk-ant-oat01-x"),
    ] {
        for base in BASES {
            assert!(refuses(&headers(&[pair]), base), "{pair:?} {base}");
            assert!(refuses(&headers(&[pair, VERSION]), base), "{pair:?} {base}");
        }
    }
}

#[test]
fn subscription_token_in_a_second_header_value_is_refused() {
    for name in ["authorization", "x-api-key"] {
        let first = (name, "Bearer sk-ant-api03-x");
        let second = match name {
            "authorization" => (name, "Bearer sk-ant-oat01-x"),
            _ => (name, "sk-ant-oat01-x"),
        };
        assert!(refuses(&headers(&[first, second]), OTHER_BASE), "{name}");
    }
}

#[test]
fn default_anthropic_base_refuses_a_bearer_that_is_not_an_api_key() {
    for value in [
        "Bearer other-token",
        "Bearer sk-ant-xyz",
        "Bearer ",
        "Bearer",
        "Basic dXNlcjpwYXNz",
        "sk-ant-api03-x",
        "",
    ] {
        let h = headers(&[VERSION, ("authorization", value)]);
        assert!(refuses(&h, ANTHROPIC_DEFAULT), "{value:?}");
        // An API key in the other header does not change this.
        let h = headers(&[
            VERSION,
            ("authorization", value),
            ("x-api-key", "sk-ant-api03-x"),
        ]);
        assert!(refuses(&h, ANTHROPIC_DEFAULT), "{value:?}");
    }
}

#[test]
fn api_keys_are_allowed() {
    for pairs in [
        &[("x-api-key", "sk-ant-api03-x")][..],
        &[("authorization", "Bearer sk-ant-api03-x")],
        &[("authorization", "bearer sk-ant-api03-x")],
        &[
            ("authorization", "Bearer sk-ant-api03-x"),
            ("x-api-key", "sk-ant-api03-x"),
        ],
        &[],
    ] {
        for base in BASES {
            assert!(!refuses(&headers(pairs), base), "{pairs:?} {base}");
            let mut with_version = headers(pairs);
            with_version.extend(headers(&[VERSION]));
            assert!(!refuses(&with_version, base), "{pairs:?} {base}");
        }
    }
}

#[test]
fn other_tokens_are_allowed_off_the_default_anthropic_path() {
    let bearer = ("authorization", "Bearer sk-proj-x");
    // OpenAI path: no version header.
    assert!(!refuses(&headers(&[bearer]), ANTHROPIC_DEFAULT));
    // A base of the user, for example a company gateway.
    assert!(!refuses(&headers(&[bearer, VERSION]), OTHER_BASE));
}
