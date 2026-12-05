#![allow(clippy::unwrap_used, reason = "test code")]

use serde_json::{Value, json};

use super::{MAX_MODELS, accept};
use crate::catalog::testkit::{Signer, catalog, model, small};
use crate::catalog::{Catalog, CatalogError, Limits, MAX_BODY_BYTES};

/// The result for a body with a good signature.
fn signed(body: &[u8], saved: Option<&str>) -> Result<Catalog, CatalogError> {
    let signer = Signer::new();
    let signature = signer.sign(body);
    accept(body, Some(&signature), &signer.public(), saved)
}

#[test]
fn a_good_signature_gives_the_catalog() {
    let found = signed(&small("2026.11.30"), None).unwrap();
    assert_eq!(found.version, "2026.11.30");
    assert_eq!(found.tier, "monthly");
    assert_eq!(found.platforms.len(), 2);
    let model = &found.platforms["openrouter"][0];
    assert_eq!(model.id, "test/one");
    assert_eq!(model.name, "Name of test/one");
    assert_eq!(model.context, Some(8000));
    assert!(model.tools);
    let limits = Limits {
        rpm: Some(10),
        rpd: None,
        tpm: Some(2000),
        tpd: None,
    };
    assert_eq!(model.limits, limits);
}

#[test]
fn a_wrong_signature_and_a_changed_body_are_refused() {
    let (signer, other) = (Signer::new(), Signer::new());
    let body = small("2026.11.30");
    let key = signer.public();
    let wrong = other.sign(&body);
    let result = accept(&body, Some(&wrong), &key, None);
    assert_eq!(result, Err(CatalogError::BadSignature));
    let mut changed = body.clone();
    changed.push(b' ');
    let signature = signer.sign(&body);
    let result = accept(&changed, Some(&signature), &key, None);
    assert_eq!(result, Err(CatalogError::BadSignature));
    // The signature is checked before the body is read.
    let result = accept(b"not JSON", Some(&signature), &key, None);
    assert_eq!(result, Err(CatalogError::BadSignature));
}

#[test]
fn a_missing_long_or_wrong_signature_header_is_refused() {
    let signer = Signer::new();
    let body = small("2026.11.30");
    let key = signer.public();
    let good = signer.sign(&body);
    assert_eq!(
        accept(&body, None, &key, None),
        Err(CatalogError::NoSignature)
    );
    let long = "A".repeat(129);
    let short = "AAAA".to_owned();
    let spaced = format!(" {good}");
    let unpadded = good.trim_end_matches('=').to_owned();
    for bad in [&long, "", "!!!!", &short, &spaced, &unpadded] {
        let result = accept(&body, Some(bad), &key, None);
        assert_eq!(result, Err(CatalogError::BadSignature), "{bad}");
    }
}

#[test]
fn a_body_over_the_limit_is_refused() {
    let body = vec![b' '; MAX_BODY_BYTES + 1];
    assert_eq!(signed(&body, None), Err(CatalogError::TooLarge));
}

#[test]
fn an_older_version_than_the_saved_one_is_refused() {
    let body = small("2026.11.29.292522");
    for saved in ["2026.11.30", "2026.11.30.516bad", "2027.1.1"] {
        let result = signed(&body, Some(saved));
        assert_eq!(result, Err(CatalogError::Old), "{saved}");
    }
    // The same version and an older saved version pass. A broken saved version does not count.
    for saved in [
        "2026.11.29.292522",
        "2026.11.29.292523",
        "2026.11.29.516bad",
        "2026.11.29",
        "2026.9.1",
        "not a version",
    ] {
        assert!(signed(&body, Some(saved)).is_ok(), "{saved}");
    }
}

/// The service sends a version with a hex build id, for example `2026.12.04.516bad`. The build
/// id has no order: only the date decides.
#[test]
fn a_version_with_a_hex_build_id_is_accepted() {
    let found = signed(&small("2026.12.04.516bad"), Some("2026.12.04.0f3a9c")).unwrap();
    assert_eq!(found.version, "2026.12.04.516bad");
}

#[test]
fn a_version_below_the_floor_is_refused() {
    for old in ["2026.06.06", "2026.6.6.999", "2025.12.31", "2026"] {
        assert_eq!(signed(&small(old), None), Err(CatalogError::Old), "{old}");
    }
    assert!(signed(&small("2026.06.07"), None).is_ok());
}

#[test]
fn a_reply_that_is_not_a_catalog_is_refused() {
    let one = model("openrouter", "m");
    let long = "1".repeat(41);
    for version in [
        "",
        "v2026.11.30",
        "2026..1",
        "2026.11.-1",
        "2026.11.30.a.b",
        "2026.11.30.a-b",
        "2026.11.30.",
        "2026.11.30.0123456789abc",
        &long,
    ] {
        let body = catalog(version, std::slice::from_ref(&one));
        let result = signed(&body, None);
        assert_eq!(result, Err(CatalogError::NotACatalog), "{version}");
    }
    for body in [
        "[]",
        "{}",
        r#"{"version":"2026.11.30","tier":"monthly"}"#,
        r#"{"version":"2026.11.30","models":[]}"#,
        r#"{"version":"2026.11.30","tier":"monthly","models":[]}"#,
        "{",
    ] {
        let result = signed(body.as_bytes(), None);
        assert_eq!(result, Err(CatalogError::NotACatalog), "{body}");
    }
}

fn with(id: &str, key: &str, value: Value) -> Value {
    let mut entry = model("openrouter", id);
    entry[key] = value;
    entry
}

#[test]
fn only_enabled_chat_models_stay() {
    let mut no_flag = model("openrouter", "no-flag");
    no_flag.as_object_mut().unwrap().remove("enabled");
    let models = [
        model("openrouter", "chat"),
        with("null-modality", "modality", Value::Null),
        with("image", "modality", json!("image")),
        with("audio", "modality", json!("audio")),
        with("new-kind", "modality", json!("video")),
        with("off", "enabled", json!(false)),
        with("text-flag", "enabled", json!("true")),
        no_flag,
        // The first entry of an id counts.
        with("chat", "contextWindow", json!(1)),
        json!("not an object"),
    ];
    let found = signed(&catalog("2026.11.30", &models), None).unwrap();
    let list = &found.platforms["openrouter"];
    let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["chat", "null-modality"]);
    assert_eq!(list[0].context, Some(8000));
}

#[test]
fn hostile_text_is_cleaned_or_dropped() {
    let hostile = "<img src=x>\u{1b}[31m\u{202e}\u{200b}\u{2066}\u{feff}\u{e0041}\r\n end ";
    let long = "n".repeat(500);
    let models = [
        with("a", "displayName", json!(hostile)),
        with("b", "displayName", json!(long)),
        with("c", "displayName", json!("\n\u{202e}")),
        with("d", "contextWindow", json!(-1)),
        with("e", "limits", json!({"rpm": "10", "rpd": 1.5})),
        with("With Spaces 1", "supportsTools", json!("yes")),
        model("openrouter", "bad\nid"),
        model("openrouter", "bad\u{202e}id"),
        model("openrouter", " edge "),
        model("openrouter", &"i".repeat(201)),
        model("bad platform", "x"),
        model("", "x"),
    ];
    let found = signed(&catalog("2026.11.30", &models), None).unwrap();
    assert_eq!(found.platforms.len(), 1);
    let list = &found.platforms["openrouter"];
    let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["With Spaces 1", "a", "b", "c", "d", "e"]);
    assert!(!list[0].tools);
    assert_eq!(list[1].name, "<img src=x>[31m end");
    assert_eq!(list[2].name, "n".repeat(100));
    // With no visible name, the id is the name.
    assert_eq!(list[3].name, "c");
    assert_eq!(list[4].context, None);
    assert_eq!(list[5].limits, Limits::default());
}

#[test]
fn a_catalog_with_too_many_models_is_refused() {
    let models: Vec<Value> = (0..=MAX_MODELS)
        .map(|n| json!({"platform": "p", "modelId": n.to_string(), "enabled": true}))
        .collect();
    let body = catalog("2026.11.30", &models);
    assert_eq!(signed(&body, None), Err(CatalogError::TooManyModels));
    let body = catalog("2026.11.30", &models[1..]);
    assert_eq!(
        signed(&body, None).unwrap().platforms["p"].len(),
        MAX_MODELS
    );
}
