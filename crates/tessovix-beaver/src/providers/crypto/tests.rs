#![allow(clippy::unwrap_used, reason = "test code")]

use super::{Binding, MasterKey, matches_hash, new_beaver_key, open, seal};
use crate::providers::from_hex;

const TEXT: &str = "sk-test-0123456789abcdef";

fn binding() -> Binding<'static> {
    Binding {
        provider: "p1",
        key: "k1",
        base_url: "https://api.example.com",
    }
}

#[test]
fn a_sealed_key_opens_only_with_the_same_master_key_and_binding() {
    let master = MasterKey::generate().unwrap();
    let (nonce, sealed) = seal(&master, binding(), TEXT).unwrap();
    assert_eq!(
        open(&master, binding(), &nonce, &sealed).as_deref(),
        Some(TEXT)
    );
    assert!(!sealed.contains(TEXT));
    assert!(!from_hex(&sealed).unwrap().windows(4).any(|w| w == b"sk-t"));

    let other = MasterKey::generate().unwrap();
    assert_eq!(open(&other, binding(), &nonce, &sealed), None);
    for changed in [
        Binding {
            provider: "p2",
            ..binding()
        },
        Binding {
            key: "k2",
            ..binding()
        },
        Binding {
            base_url: "https://evil.example",
            ..binding()
        },
        // The same bytes with a different split.
        Binding {
            provider: "p1k",
            key: "1",
            ..binding()
        },
    ] {
        assert_eq!(open(&master, changed, &nonce, &sealed), None);
    }
}

#[test]
fn damaged_data_does_not_open() {
    let master = MasterKey::generate().unwrap();
    let (nonce, sealed) = seal(&master, binding(), TEXT).unwrap();
    let first = if sealed.starts_with('0') { "1" } else { "0" };
    let flipped = format!("{first}{}", &sealed[1..]);
    for (nonce, sealed) in [
        (nonce.as_str(), flipped.as_str()),
        (nonce.as_str(), &sealed[2..]),
        (nonce.as_str(), ""),
        (nonce.as_str(), "zz"),
        (&nonce[2..], sealed.as_str()),
        ("", sealed.as_str()),
    ] {
        assert_eq!(open(&master, binding(), nonce, sealed), None);
    }
}

#[test]
fn each_save_has_a_new_nonce() {
    let master = MasterKey::generate().unwrap();
    let (one, first) = seal(&master, binding(), TEXT).unwrap();
    let (two, second) = seal(&master, binding(), TEXT).unwrap();
    assert_eq!(one.len(), 24);
    assert_ne!(one, two);
    assert_ne!(first, second);
}

#[test]
fn a_master_key_has_exactly_32_bytes() {
    assert!(MasterKey::from_hex(&"ab".repeat(32)).is_some());
    assert!(MasterKey::from_hex(&"AB".repeat(32)).is_some());
    for bad in [
        String::new(),
        "ab".repeat(31),
        "ab".repeat(33),
        "a".repeat(63),
        "g".repeat(64),
        format!("{} ", "ab".repeat(32)),
        "é".repeat(32),
    ] {
        assert!(MasterKey::from_hex(&bad).is_none(), "{bad}");
    }
    let one = MasterKey::generate().unwrap();
    assert!(one != MasterKey::generate().unwrap());
}

#[test]
fn a_beaver_key_matches_only_its_own_hash() {
    let (key, hash) = new_beaver_key().unwrap();
    let (other, _) = new_beaver_key().unwrap();
    assert_eq!(key.len(), "beaver-".len() + 64);
    let secret = key.strip_prefix("beaver-").unwrap();
    assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(key, other);
    assert!(!hash.contains(secret));
    let saved = from_hex(&hash).unwrap();
    assert!(matches_hash(&saved, key.as_bytes()));
    let long = format!("{key}0");
    for bad in ["", "beaver-", &key[..70], &long, &other, &hash] {
        assert!(!matches_hash(&saved, bad.as_bytes()), "{bad}");
    }
}
