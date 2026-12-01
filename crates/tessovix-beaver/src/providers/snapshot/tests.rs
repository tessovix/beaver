#![allow(clippy::unwrap_used, reason = "test code")]

use serde_json::{Value, json};

use super::{Route, Snapshot, Upstream};
use crate::providers::change::apply;
use crate::providers::{ApiKind, MasterKey, OffCause, OffReason, ProviderFile, crypto};

const APIS: [ApiKind; 3] = [ApiKind::Chat, ApiKind::Messages, ApiKind::Responses];

fn master() -> MasterKey {
    MasterKey::from_bytes(&[3; 32]).unwrap()
}

fn change(file: &mut ProviderFile, value: Value) {
    let change = serde_json::from_value(value).unwrap();
    apply(file, change, Some(&master())).unwrap();
}

/// One provider at `base` with these keys, selected for each API.
fn file(base: &str, auth: &str, keys: &[&str]) -> ProviderFile {
    let mut file = ProviderFile::default();
    let add = json!({"action": "add_provider", "name": "p", "base_url": base,
        "messages_auth": auth});
    change(&mut file, add);
    let id = file.providers[0].id.clone();
    for key in keys {
        let add = json!({"action": "add_key", "provider": id, "name": "k", "key": key});
        change(&mut file, add);
    }
    for api in ["chat", "messages", "responses"] {
        let select = json!({"action": "select", "api": api, "provider": id});
        change(&mut file, select);
    }
    file
}

fn ready(snapshot: &Snapshot, api: ApiKind) -> &Upstream {
    match snapshot.route(api) {
        Route::Ready(upstream) => upstream,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_first_enabled_key_goes_in_the_header_of_the_api() {
    let mut file = file(
        "https://api.example.com",
        "x-api-key",
        &["one", "two", "six"],
    );
    file.providers[0].keys[0].enabled = false;
    let snapshot = Snapshot::build(&file, Some(&master()));
    for api in [ApiKind::Chat, ApiKind::Responses] {
        let (name, value) = &ready(&snapshot, api).auth;
        assert_eq!(
            (name.as_str(), value.to_str().unwrap()),
            ("authorization", "Bearer two")
        );
    }
    let upstream = ready(&snapshot, ApiKind::Messages);
    assert_eq!(upstream.auth.0.as_str(), "x-api-key");
    assert_eq!(upstream.auth.1.to_str().unwrap(), "two");
    assert_eq!(upstream.base, "https://api.example.com");
    assert!(!upstream.direct && upstream.seller.is_none());
    let shown = format!("{snapshot:?}");
    assert!(
        !shown.contains("two") && !shown.contains("Bearer"),
        "{shown}"
    );
}

#[test]
fn bearer_loopback_and_seller_follow_the_provider() {
    let local = file("http://127.0.0.1:9", "bearer", &["one"]);
    let snapshot = Snapshot::build(&local, Some(&master()));
    let upstream = ready(&snapshot, ApiKind::Messages);
    assert_eq!(upstream.auth.0.as_str(), "authorization");
    assert!(upstream.direct);
    let seller = file("https://api.deepseek.com/anthropic", "bearer", &["one"]);
    let snapshot = Snapshot::build(&seller, Some(&master()));
    assert!(ready(&snapshot, ApiKind::Chat).seller.is_some());
}

#[test]
fn without_a_usable_key_no_route_is_ready() {
    let empty = Snapshot::default();
    let no_key = Snapshot::build(&file("https://a.example", "bearer", &[]), Some(&master()));
    let saved = file("https://a.example", "bearer", &["one", "two"]);
    let missing = Snapshot::build(&saved, None);
    let other = MasterKey::from_bytes(&[4; 32]).unwrap();
    let wrong = Snapshot::build(&saved, Some(&other));
    // A changed address in the file stops the decryption.
    let mut moved = saved.clone();
    moved.providers[0].base_url = "https://evil.example".to_owned();
    let moved = Snapshot::build(&moved, Some(&master()));
    for api in APIS {
        assert!(matches!(empty.route(api), Route::NoProvider));
        assert!(matches!(no_key.route(api), Route::NoKey));
        for snapshot in [&missing, &wrong, &moved] {
            assert!(matches!(snapshot.route(api), Route::Unreadable));
        }
    }
}

#[test]
fn only_the_current_beaver_key_matches() {
    let (key, hash) = crypto::new_beaver_key().unwrap();
    assert!(!Snapshot::default().is_beaver_key(key.as_bytes()));
    assert!(!Snapshot::default().is_beaver_key(b""));
    let file = ProviderFile {
        beaver_key_sha256: Some(hash),
        ..ProviderFile::default()
    };
    // The Beaver key needs no master key.
    let snapshot = Snapshot::build(&file, None);
    assert!(snapshot.is_beaver_key(key.as_bytes()));
    let (old, _) = crypto::new_beaver_key().unwrap();
    assert!(!snapshot.is_beaver_key(old.as_bytes()));
}

#[test]
fn an_address_on_this_machine_has_its_port() {
    for (base, port) in [
        ("http://127.0.0.1:4000", Some(4000)),
        ("http://localhost:4000/api", Some(4000)),
        ("http://[::1]:4000", Some(4000)),
        ("http://localhost", Some(80)),
        ("https://127.0.0.2:4000", Some(4000)),
        ("https://127.1.2.3", Some(443)),
        ("https://[::ffff:127.0.0.1]:4000", Some(4000)),
        ("https://0.0.0.0:4000", Some(4000)),
        ("https://[::]:4000", Some(4000)),
        ("https://localhost.:4000", Some(4000)),
        ("https://a.localhost:4000", Some(4000)),
        ("https://api.example.com:4000", None),
        ("https://localhost.example.com:4000", None),
        ("https://192.168.1.2:4000", None),
    ] {
        let saved = file(base, "bearer", &["one"]);
        let snapshot = Snapshot::build(&saved, Some(&master()));
        assert_eq!(ready(&snapshot, ApiKind::Chat).local_port, port, "{base}");
    }
}

#[test]
fn a_route_gets_only_the_good_list_of_its_provider_and_address() {
    let saved = file("https://a.example", "bearer", &["one"]);
    let id = saved.providers[0].id.clone();
    let list = |base: &str, fetched: Value| {
        json!({"base_url": base, "attempted_ms": 2, "fetched_ms": fetched, "error": null,
            "models": {"m": {"free": true, "input": null, "output": null,
                "cache_read": null, "cache_write": null}}})
    };
    let with = |provider: &str, list: Value| {
        let cache = serde_json::from_value(json!({"providers": {provider: list}})).unwrap();
        let snapshot = Snapshot::build(&saved, Some(&master())).with_models(&cache);
        APIS.map(|api| ready(&snapshot, api).list.is_some())
    };
    let good = list("https://a.example", json!(1));
    assert_eq!(with(&id, good.clone()), [true; 3]);
    assert_eq!(with("other", good), [false; 3]);
    let old_base = list("https://b.example", json!(1));
    assert_eq!(with(&id, old_base), [false; 3]);
    let never = list("https://a.example", Value::Null);
    assert_eq!(with(&id, never), [false; 3]);
}

#[test]
fn the_free_only_switch_of_the_first_enabled_key_applies() {
    let mut saved = file("https://a.example", "bearer", &["one", "two"]);
    saved.providers[0].keys[1].free_only = true;
    let free_only = |saved: &ProviderFile| {
        let snapshot = Snapshot::build(saved, Some(&master()));
        ready(&snapshot, ApiKind::Chat).free_only
    };
    assert!(!free_only(&saved));
    saved.providers[0].keys[0].enabled = false;
    assert!(free_only(&saved));
}

/// The id and the header value of each candidate of the chat route.
fn candidates(file: &ProviderFile) -> Vec<(String, String)> {
    let snapshot = Snapshot::build(file, Some(&master()));
    let upstream = ready(&snapshot, ApiKind::Chat);
    let first = upstream.keys.first();
    assert!(first.is_none_or(|key| key.auth == upstream.auth.1));
    let keys = upstream.keys.iter();
    keys.map(|k| (k.id.clone(), k.auth.to_str().unwrap().to_owned()))
        .collect()
}

#[test]
fn rotation_uses_the_enabled_keys_that_open_with_one_free_only_value() {
    let keys = ["off", "bad", "one", "free", "two"];
    let mut file = file("https://a.example", "bearer", &keys);
    assert!(candidates(&file).is_empty(), "no rotation");
    file.providers[0].rotate = true;
    file.providers[0].keys[0].enabled = false;
    file.providers[0].keys[0].free_only = true;
    file.providers[0].keys[1].ciphertext = "00".repeat(20);
    file.providers[0].keys[3].free_only = true;
    let ids: Vec<_> = file.providers[0]
        .keys
        .iter()
        .map(|k| k.id.clone())
        .collect();
    let want = |index: usize, key: &str| (ids[index].clone(), format!("Bearer {key}"));
    assert_eq!(candidates(&file), [want(2, "one"), want(4, "two")]);
    let snapshot = Snapshot::build(&file, Some(&master()));
    let upstream = ready(&snapshot, ApiKind::Chat);
    assert!(!upstream.free_only && upstream.keys[0].auth.is_sensitive());
    let shown = format!("{snapshot:?}");
    assert!(shown.contains("Candidate"), "{shown}");
    assert!(!shown.contains("Bearer"), "{shown}");
    assert!(!shown.contains(&file.providers[0].keys[2].ciphertext));
    // The first enabled key decides, also if the master key does not open it.
    file.providers[0].keys[1].free_only = true;
    assert_eq!(candidates(&file), [want(3, "free")]);
    assert!(ready(&Snapshot::build(&file, Some(&master())), ApiKind::Chat).free_only);
    // The model list and delegation use only the first enabled key.
    let route = Snapshot::route_of(&file.providers[0], ApiKind::Chat, Some(&master()));
    assert!(matches!(route, Route::Unreadable));
}

#[test]
fn rotation_with_no_usable_key_is_not_ready() {
    let mut file = file("https://a.example", "bearer", &["one"]);
    file.providers[0].rotate = true;
    let route = |file: &ProviderFile, master: Option<&MasterKey>| {
        format!("{:?}", Snapshot::build(file, master).route(ApiKind::Chat))
    };
    assert_eq!(route(&file, None), "Unreadable");
    file.providers[0].keys[0].enabled = false;
    assert_eq!(route(&file, Some(&master())), "NoKey");
}

#[test]
fn a_key_that_beaver_turned_off_still_decides_the_free_only_value() {
    for (free_first, rotate) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut file = file("https://a.example", "bearer", &["one", "two"]);
        file.providers[0].rotate = rotate;
        file.providers[0].keys[0].free_only = free_first;
        file.providers[0].keys[1].free_only = !free_first;
        file.providers[0].keys[0].enabled = false;
        // The user turned the key off: the next enabled key is the first one.
        let snapshot = Snapshot::build(&file, Some(&master()));
        assert_eq!(ready(&snapshot, ApiKind::Chat).free_only, !free_first);
        file.providers[0].keys[0].off_reason = Some(OffReason {
            cause: OffCause::Blocked,
            at_ms: 1,
        });
        let snapshot = Snapshot::build(&file, Some(&master()));
        assert!(matches!(snapshot.route(ApiKind::Chat), Route::NoKey));
        // Delegation and the model list use this function.
        let route = Snapshot::route_of(&file.providers[0], ApiKind::Chat, Some(&master()));
        assert!(matches!(route, Route::NoKey), "{route:?}");
        // A key with the same value is usable.
        file.providers[0].keys[1].free_only = free_first;
        let snapshot = Snapshot::build(&file, Some(&master()));
        assert_eq!(ready(&snapshot, ApiKind::Chat).free_only, free_first);
    }
}
