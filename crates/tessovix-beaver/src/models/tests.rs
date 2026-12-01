use std::collections::BTreeMap;

use serde_json::json;

use super::{Model, ModelList, PlanError, REFRESH_MS, STALE_MS, plan};
use crate::providers::{Change, OffCause, OffReason, Store};
use crate::usage::Usage;

const BASE: &str = "https://a.example";
const NOW: u64 = 10_000_000_000;

fn list(fetched_ms: Option<u64>, model: Model) -> ModelList {
    ModelList {
        base_url: BASE.to_owned(),
        attempted_ms: fetched_ms.unwrap_or(NOW),
        fetched_ms,
        error: None,
        models: BTreeMap::from([("m".to_owned(), model)]),
    }
}

fn free() -> Model {
    Model {
        free: true,
        ..Model::default()
    }
}

#[test]
fn a_list_is_fresh_for_24_hours() {
    assert_eq!(STALE_MS, 24 * 3_600_000);
    for (fetched, fresh) in [
        (Some(NOW), true),
        (Some(NOW - STALE_MS), true),
        (Some(NOW - STALE_MS - 1), false),
        // A time after now: the clock is not correct, so the list proves nothing.
        (Some(NOW + 1), false),
        (None, false),
    ] {
        assert_eq!(list(fetched, free()).is_fresh(NOW), fresh, "{fetched:?}");
    }
}

#[test]
fn a_list_is_due_after_6_hours_or_for_a_new_address() {
    assert_eq!(REFRESH_MS, 6 * 3_600_000);
    let old = list(Some(NOW - REFRESH_MS + 1), free());
    assert!(!old.is_due(BASE, NOW, false) && !old.is_due(BASE, NOW, true));
    assert!(old.is_due("https://b.example", NOW, false));
    assert!(old.is_due(BASE, NOW + 1, false));
    assert!(old.is_due(BASE, 0, false));
    // A failed try is the last try. At the start, the age of the good list counts.
    let mut failed = list(Some(NOW - REFRESH_MS), free());
    failed.attempted_ms = NOW;
    assert!(!failed.is_due(BASE, NOW, false));
    assert!(failed.is_due(BASE, NOW, true));
    assert!(list(None, free()).is_due(BASE, NOW, true));
    assert!(!list(None, free()).is_due(BASE, NOW, false));
}

#[test]
fn the_price_is_the_price_of_the_list_for_the_exact_id() {
    let usage = Usage {
        input_tokens: Some(1_000_000),
        cache_read_tokens: Some(1_000_000),
        cache_write_tokens: Some(1_000_000),
        output_tokens: Some(1_000_000),
        error: None,
    };
    let cost = |model: Model, id: &str| {
        let price = list(Some(NOW), model).price(id)?;
        price.cost(&usage, NOW)
    };
    let paid = Model {
        free: false,
        input: Some(1.0),
        output: Some(2.0),
        cache_read: Some(0.5),
        cache_write: Some(4.0),
    };
    assert_eq!(cost(paid, "m"), Some(7.5));
    // With no cache price, the input price applies.
    let no_cache = Model {
        cache_read: None,
        cache_write: None,
        ..paid
    };
    assert_eq!(cost(no_cache, "m"), Some(5.0));
    assert_eq!(cost(free(), "m"), Some(0.0));
    for id in ["M", "m ", "vendor/m", ""] {
        assert_eq!(cost(paid, id), None, "{id:?}");
    }
    for part in [
        Model {
            input: None,
            ..paid
        },
        Model {
            output: None,
            ..paid
        },
        Model {
            input: Some(-1.0),
            ..paid
        },
    ] {
        assert_eq!(cost(part, "m"), None);
    }
}

#[test]
fn only_a_free_model_of_the_list_is_free() {
    let free = list(Some(NOW), free());
    assert!(free.is_free("m") && !free.is_free("M") && !free.is_free("other"));
    assert!(!list(Some(NOW), Model::default()).is_free("m"));
}

#[test]
fn a_free_key_that_beaver_turned_off_gives_no_list_request_for_a_paid_key() {
    let home = std::env::temp_dir().join(format!("beaver-plan-{}", uuid::Uuid::new_v4()));
    let store = Store::new(&home.join("config"), &home.join("data"), None);
    let change = |value| {
        let change: Change = serde_json::from_value(value).unwrap();
        store.change(change).unwrap();
    };
    let provider = || store.read().unwrap().unwrap().providers[0].clone();
    change(json!({"action": "add_provider", "name": "p", "base_url": "https://a.example"}));
    let id = provider().id;
    for key in ["sk-invented-free", "sk-invented-paid"] {
        change(json!({"action": "add_key", "provider": id, "name": "k", "key": key}));
    }
    let free = provider().keys[0].clone();
    change(
        json!({"action": "update_key", "provider": id, "key_id": free.id, "name": "k",
        "enabled": true, "free_only": true}),
    );
    assert!(plan(&store, &id).unwrap().upstream.free_only);
    let reason = OffReason {
        cause: OffCause::Blocked,
        at_ms: 1,
    };
    let off = store.turn_off(&id, &free.id, &free.ciphertext, reason);
    assert!(off.unwrap());
    assert!(matches!(plan(&store, &id), Err(PlanError::NoKey)));
    std::fs::remove_dir_all(&home).unwrap();
}
