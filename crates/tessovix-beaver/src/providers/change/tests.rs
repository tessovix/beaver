#![allow(clippy::unwrap_used, reason = "test code")]

use serde_json::json;

use super::{Change, apply, turn_off};
use crate::providers::{ApiKind, MasterKey, OffCause, OffReason, ProviderError, ProviderFile};

const KEY: &str = "sk-test-0123456789abcdef";

fn change(file: &mut ProviderFile, value: serde_json::Value) -> Result<(), ProviderError> {
    let master = MasterKey::from_bytes(&[7; 32]).unwrap();
    apply(file, serde_json::from_value(value).unwrap(), Some(&master))
}

/// A file with one provider, and its id.
fn one() -> (ProviderFile, String) {
    let mut file = ProviderFile::default();
    let add = json!({"action": "add_provider", "name": "Example",
        "base_url": "https://api.example.com/"});
    change(&mut file, add).unwrap();
    let id = file.providers[0].id.clone();
    (file, id)
}

fn add_key(file: &mut ProviderFile, id: &str, key: &str) -> Result<(), ProviderError> {
    let value = json!({"action": "add_key", "provider": id, "name": "main", "key": key});
    change(file, value)
}

#[test]
fn a_saved_key_is_encrypted_and_has_its_last_characters() {
    let (mut file, id) = one();
    assert_eq!(file.providers[0].base_url, "https://api.example.com");
    add_key(&mut file, &id, KEY).unwrap();
    add_key(&mut file, &id, "short").unwrap();
    let keys = &file.providers[0].keys;
    assert_eq!(
        (keys[0].last4.as_str(), keys[1].last4.as_str()),
        ("cdef", "")
    );
    assert!(keys[0].enabled);
    assert_ne!(keys[0].nonce, keys[1].nonce);
    let text = serde_json::to_string(&file).unwrap();
    assert!(!text.contains(KEY) && !text.contains("short"), "{text}");
}

#[test]
fn key_text_has_rules() {
    let (mut file, id) = one();
    for key in ["a", &"k".repeat(512)] {
        add_key(&mut file, &id, key).unwrap();
    }
    let long = "k".repeat(513);
    for bad in ["", " a", "a b", "a\n", "é", "a\u{7f}", long.as_str()] {
        let result = add_key(&mut file, &id, bad);
        assert!(matches!(result, Err(ProviderError::KeyText)), "{bad:?}");
    }
    for bad in ["sk-ant-oat01-x", "SK-ANT-OAT01-x", "beaver-0", "Beaver-x"] {
        let error = add_key(&mut file, &id, bad).unwrap_err();
        assert!(matches!(error, ProviderError::KeyRefused), "{bad}");
        assert!(!error.to_string().contains(bad));
    }
    assert_eq!(file.providers[0].keys.len(), 2);
    add_key(&mut file, &id, "sk-ant-api03-x").unwrap();
}

#[test]
fn delegation_is_off_until_the_user_turns_it_on_and_a_new_address_ends_it() {
    let (mut file, id) = one();
    assert!(!file.providers[0].delegate);
    let set = |on: bool| json!({"action": "set_delegate", "id": id, "delegate": on});
    change(&mut file, set(true)).unwrap();
    assert!(file.providers[0].delegate);
    let update = |url: &str| {
        json!({"action": "update_provider", "id": id, "name": "Example", "base_url": url,
            "messages_auth": "bearer"})
    };
    change(&mut file, update("https://api.example.com")).unwrap();
    assert!(file.providers[0].delegate);
    change(&mut file, update("https://other.example.com")).unwrap();
    assert!(!file.providers[0].delegate);
    let unknown = json!({"action": "set_delegate", "id": "nobody", "delegate": true});
    assert!(change(&mut file, unknown).is_err());
    let off: Change = serde_json::from_value(set(false)).unwrap();
    let on: Change = serde_json::from_value(set(true)).unwrap();
    assert!(off.is_removal() && !on.is_removal());
}

#[test]
fn each_saved_key_opens_only_with_the_correct_master_key() {
    let (mut file, id) = one();
    add_key(&mut file, &id, KEY).unwrap();
    add_key(&mut file, &id, "second-invented").unwrap();
    let master = MasterKey::from_bytes(&[7; 32]).unwrap();
    let keys = file.key_texts(&master).unwrap();
    assert_eq!(keys, [KEY, "second-invented"]);
    let other = MasterKey::from_bytes(&[8; 32]).unwrap();
    assert_eq!(file.key_texts(&other), None);
}

#[test]
fn a_new_base_address_removes_the_keys_and_a_new_name_does_not() {
    let (mut file, id) = one();
    add_key(&mut file, &id, KEY).unwrap();
    let update = |name: &str, url: &str| {
        json!({"action": "update_provider", "id": id, "name": name, "base_url": url,
            "messages_auth": "bearer"})
    };
    // A final slash gives the same address.
    change(&mut file, update("New", "https://api.example.com/")).unwrap();
    assert_eq!(file.providers[0].keys.len(), 1);
    assert_eq!(file.providers[0].name, "New");
    assert!(change(&mut file, update("New", "http://api.example.com")).is_err());
    assert_eq!(file.providers[0].keys.len(), 1);
    change(&mut file, update("New", "https://other.example.com")).unwrap();
    assert!(file.providers[0].keys.is_empty());
}

#[test]
fn keys_and_providers_can_change_and_go_away() {
    let (mut file, id) = one();
    add_key(&mut file, &id, KEY).unwrap();
    let key_id = file.providers[0].keys[0].id.clone();
    let update = json!({"action": "update_key", "provider": id, "key_id": key_id,
        "name": "spare", "enabled": false});
    change(&mut file, update).unwrap();
    let key = &file.providers[0].keys[0];
    assert_eq!((key.name.as_str(), key.enabled), ("spare", false));
    for api in ["chat", "messages", "responses"] {
        let select = json!({"action": "select", "api": api, "provider": id});
        change(&mut file, select).unwrap();
    }
    assert_eq!(file.selected.of(ApiKind::Responses), Some(id.as_str()));
    let none = json!({"action": "select", "api": "chat", "provider": null});
    change(&mut file, none).unwrap();
    assert_eq!(file.selected.of(ApiKind::Chat), None);
    let remove = json!({"action": "remove_key", "provider": id, "key_id": key_id});
    change(&mut file, remove.clone()).unwrap();
    assert!(matches!(
        change(&mut file, remove),
        Err(ProviderError::NotFound)
    ));
    let remove = json!({"action": "remove_provider", "id": id});
    change(&mut file, remove).unwrap();
    assert!(file.providers.is_empty());
    assert_eq!(file.selected, Default::default());
}

#[test]
fn an_unknown_id_and_a_full_list_are_refused() {
    let (mut file, id) = one();
    let select = json!({"action": "select", "api": "chat", "provider": "nobody"});
    assert!(change(&mut file, select).is_err());
    assert!(add_key(&mut file, "nobody", KEY).is_err());
    for _ in 0..32 {
        add_key(&mut file, &id, KEY).unwrap();
    }
    let full = add_key(&mut file, &id, KEY);
    assert!(matches!(full, Err(ProviderError::KeyLimit)));
    let add = json!({"action": "add_provider", "name": "n", "base_url": "https://a.example"});
    for _ in 1..32 {
        change(&mut file, add.clone()).unwrap();
    }
    assert!(matches!(
        change(&mut file, add),
        Err(ProviderError::ProviderLimit)
    ));
}

#[test]
fn a_key_needs_a_master_key() {
    let (mut file, id) = one();
    let add: Change = serde_json::from_value(
        json!({"action": "add_key", "provider": id, "name": "main", "key": KEY}),
    )
    .unwrap();
    let before = file.clone();
    assert!(matches!(
        apply(&mut file, add, None),
        Err(ProviderError::MasterMissing)
    ));
    assert_eq!(file, before);
}

#[test]
fn an_unknown_action_or_field_is_not_a_change() {
    for bad in [
        json!({"action": "reveal_key"}),
        json!({"action": "remove_provider", "id": "a", "extra": 1}),
        json!({"action": "select", "api": "other", "provider": null}),
        json!({"id": "a"}),
    ] {
        assert!(
            serde_json::from_value::<Change>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn a_file_with_no_free_only_field_stays_valid() {
    let (mut file, id) = one();
    add_key(&mut file, &id, KEY).unwrap();
    assert!(!file.providers[0].keys[0].free_only);
    let mut value = serde_json::to_value(&file).unwrap();
    let key = value["providers"][0]["keys"][0].as_object_mut().unwrap();
    assert!(key.remove("free_only").is_some());
    let old = ProviderFile::parse(value.to_string().as_bytes()).unwrap();
    assert_eq!(old, file);
}

#[test]
fn rotation_is_off_until_the_user_turns_it_on_and_a_new_address_ends_it() {
    let (mut file, id) = one();
    assert!(!file.providers[0].rotate);
    let set = |on: bool| json!({"action": "set_rotate", "id": id, "rotate": on});
    change(&mut file, set(true)).unwrap();
    assert!(file.providers[0].rotate);
    let update = |url: &str| {
        json!({"action": "update_provider", "id": id, "name": "Example", "base_url": url,
            "messages_auth": "bearer"})
    };
    change(&mut file, update("https://api.example.com")).unwrap();
    assert!(file.providers[0].rotate);
    change(&mut file, update("https://other.example.com")).unwrap();
    assert!(!file.providers[0].rotate);
    // The end of rotation works with no master key. The start does not.
    let parse = |value| serde_json::from_value::<Change>(value).unwrap();
    assert!(parse(set(false)).is_removal() && !parse(set(true)).is_removal());
}

#[test]
fn only_the_same_ciphertext_turns_off_and_each_update_clears_the_reason() {
    let (mut file, id) = one();
    add_key(&mut file, &id, KEY).unwrap();
    let key = file.providers[0].keys[0].clone();
    let reason = OffReason {
        cause: OffCause::Blocked,
        at_ms: 7,
    };
    for (provider, key_id, ciphertext) in [
        ("other", key.id.as_str(), key.ciphertext.as_str()),
        (&id, "other", &key.ciphertext),
        (&id, &key.id, "00"),
    ] {
        assert!(!turn_off(&mut file, provider, key_id, ciphertext, reason));
    }
    assert_eq!(file.providers[0].keys[0], key);
    assert!(!serde_json::to_string(&file).unwrap().contains("off_reason"));
    assert!(turn_off(&mut file, &id, &key.id, &key.ciphertext, reason));
    let off = &file.providers[0].keys[0];
    assert!(!off.enabled);
    assert_eq!(off.off_reason, Some(reason));
    let text = serde_json::to_string(&file).unwrap();
    assert!(
        text.contains(r#""off_reason":{"cause":"blocked","at_ms":7}"#),
        "{text}"
    );
    assert_eq!(ProviderFile::parse(text.as_bytes()).unwrap(), file);
    let update = json!({"action": "update_key", "provider": id, "key_id": key.id,
        "name": "main", "enabled": false});
    change(&mut file, update).unwrap();
    assert_eq!(file.providers[0].keys[0].off_reason, None);
}
