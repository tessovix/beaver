use super::{Query, render};
use crate::models::Cache;
use crate::providers::{MessagesAuth, OffCause, OffReason, Provider, SavedKey};

fn key(enabled: bool, off_reason: Option<OffReason>) -> SavedKey {
    SavedKey {
        id: "k1".to_owned(),
        name: "main".to_owned(),
        last4: String::new(),
        nonce: String::new(),
        ciphertext: String::new(),
        enabled,
        free_only: false,
        off_reason,
    }
}

fn provider(keys: Vec<SavedKey>) -> Provider {
    Provider {
        id: "p1".to_owned(),
        name: "Fake".to_owned(),
        base_url: "https://api.example.com".to_owned(),
        messages_auth: MessagesAuth::default(),
        delegate: true,
        rotate: true,
        keys,
    }
}

#[test]
fn a_key_that_beaver_turned_off_gives_no_usable_key() {
    let off = OffReason {
        cause: OffCause::Blocked,
        at_ms: 5,
    };
    let provider = provider(vec![key(false, Some(off))]);
    let text = render(&[&provider], &Cache::default(), &Query::default(), 10);
    assert!(text.contains("No usable key exists"), "{text}");
    assert!(!text.contains("No key is on"), "{text}");
}
