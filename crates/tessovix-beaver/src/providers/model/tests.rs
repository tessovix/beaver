#![allow(clippy::unwrap_used, reason = "test code")]

use serde_json::{Value, json};

use super::{MessagesAuth, ProviderFile, checked_name, last4};

fn key(id: &str) -> Value {
    json!({"id": id, "name": "main", "last4": "cdef", "nonce": "0".repeat(24),
        "ciphertext": "ab".repeat(20), "enabled": true})
}

fn provider(id: &str) -> Value {
    json!({"id": id, "name": "Example", "base_url": "https://api.example.com",
        "keys": [key(&format!("{id}-key"))]})
}

fn file() -> Value {
    json!({"version": 1, "beaver_key_sha256": "a".repeat(64),
        "selected": {"chat": "p1", "messages": null}, "providers": [provider("p1")]})
}

fn parse(value: &Value) -> Result<ProviderFile, crate::providers::ProviderError> {
    ProviderFile::parse(value.to_string().as_bytes())
}

#[test]
fn a_correct_file_has_x_api_key_by_default() {
    let read = parse(&file()).unwrap();
    assert_eq!(read.providers[0].messages_auth, MessagesAuth::XApiKey);
    assert_eq!(read.selected.chat.as_deref(), Some("p1"));
    assert!(read.has_keys());
    let text = serde_json::to_value(&read).unwrap();
    assert_eq!(text["providers"][0]["messages_auth"], "x-api-key");
    assert!(!ProviderFile::default().has_keys());
}

#[test]
fn an_unknown_field_or_a_broken_rule_makes_the_file_invalid() {
    let many = |count: usize| (0..count).map(|n| provider(&format!("p{n}"))).collect();
    let keys = (0..33).map(|n| key(&format!("k{n}"))).collect();
    let cases: Vec<(&str, Value)> = vec![
        ("/extra", json!(1)),
        ("/selected/other", json!(null)),
        ("/providers/0/free_only", json!(true)),
        ("/providers/0/keys/0/state", json!("paused")),
        ("/version", json!(2)),
        ("/beaver_key_sha256", json!("abc")),
        ("/beaver_key_sha256", json!("g".repeat(64))),
        ("/selected/chat", json!("nobody")),
        ("/providers", Value::Array(many(33))),
        ("/providers", json!([provider("p1"), provider("p1")])),
        ("/providers/0/id", json!("")),
        ("/providers/0/name", json!("")),
        ("/providers/0/name", json!("n".repeat(65))),
        ("/providers/0/name", json!("a\nb")),
        ("/providers/0/base_url", json!("http://api.example.com")),
        ("/providers/0/base_url", json!("https://api.example.com/")),
        ("/providers/0/messages_auth", json!("basic")),
        ("/providers/0/keys", Value::Array(keys)),
        ("/providers/0/keys/0/id", json!("p1")),
        ("/providers/0/keys/0/last4", json!("abcde")),
        ("/providers/0/keys/0/nonce", json!("00")),
        ("/providers/0/keys/0/ciphertext", json!("zz")),
        ("/providers/0/keys/0/ciphertext", json!("ab".repeat(529))),
    ];
    for (pointer, new) in cases {
        let mut value = file();
        let (parent, name) = pointer.rsplit_once('/').unwrap();
        value.pointer_mut(parent).unwrap()[name] = new;
        assert!(parse(&value).is_err(), "{pointer}");
    }
    assert!(ProviderFile::parse(b"").is_err());
}

#[test]
fn the_limits_of_a_file_are_permitted() {
    let mut value = file();
    value["providers"] = (0..32).map(|n| provider(&format!("p{n}"))).collect();
    value["selected"] = json!({});
    assert!(parse(&value).is_ok());
}

#[test]
fn an_error_and_a_debug_output_show_no_key_data() {
    let error = ProviderFile::parse(br#"{"version": "SECRET"}"#).unwrap_err();
    assert!(!format!("{error} {error:?}").contains("SECRET"));
    let read = parse(&file()).unwrap();
    let text = format!("{read:?}");
    assert!(!text.contains("cdef") && !text.contains("abab"), "{text}");
}

#[test]
fn names_and_last_characters_have_limits() {
    assert_eq!(checked_name("  My key  ").unwrap(), "My key");
    assert!(checked_name(&"é".repeat(64)).is_ok());
    for bad in ["", "   ", "a\u{7}", &"a".repeat(65)] {
        assert!(checked_name(bad).is_err(), "{bad:?}");
    }
    assert_eq!(last4("abcdefghijkl"), "ijkl");
    assert_eq!(last4("abcdefghijk"), "");
    assert_eq!(last4(""), "");
}
