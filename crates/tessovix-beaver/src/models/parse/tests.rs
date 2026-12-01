//! All data here is invented.

use serde_json::{Value, json};

use super::{MAX_MODELS, parse};
use crate::models::Model;

fn one(mut entry: Value) -> Model {
    entry["id"] = json!("m");
    let body = json!({ "data": [entry] }).to_string();
    parse(body.as_bytes())
        .expect("a list")
        .remove("m")
        .expect("the model")
}

fn per_million(tier: &str, input: Value, output: Value) -> Value {
    json!({"access_tier": tier,
        "pricing": {"currency": "USD", "unit": "per_1m_tokens", "input": input, "output": output}})
}

fn per_token(prompt: &str, completion: &str) -> Value {
    json!({"pricing": {"prompt": prompt, "completion": completion}})
}

#[test]
fn zero_prices_or_a_free_tier_make_a_model_free() {
    for entry in [
        per_million("free", json!(0), json!(0.0)),
        json!({"access_tier": "free", "min_plan_usd": 0}),
        json!({"min_plan_usd": 0.0, "pricing": {"prompt": "0", "completion": "0"}}),
        per_token("0", "0"),
        json!({"access_tier": "free"}),
        json!({"access_tier": "free", "pricing": {}}),
        json!({"pricing": {"input": 0, "output": 0}}),
        json!({"pricing": {"prompt": "0", "completion": "0", "image": "0", "request": 0},
            "architecture": {"output_modalities": ["text"]}}),
    ] {
        assert!(one(entry.clone()).free, "{entry}");
    }
}

#[test]
fn a_price_above_zero_negative_or_unreadable_is_not_free() {
    for bad in [
        json!(0.1),
        json!("0.000001"),
        json!(-1),
        json!("-1"),
        json!("free"),
        json!(""),
        json!("NaN"),
        json!("inf"),
        json!(null),
        json!([]),
        json!({"prompt": "0"}),
        json!(false),
    ] {
        for entry in [
            json!({"access_tier": "free", "pricing": {"web_search": bad}}),
            json!({"pricing": {"prompt": "0", "completion": "0", "other": bad}}),
            json!({"pricing": {"prompt": bad, "completion": "0"}}),
        ] {
            assert!(!one(entry.clone()).free, "{entry}");
        }
    }
}

#[test]
fn no_price_and_no_free_tier_is_not_free_whatever_the_name() {
    for entry in [
        json!({}),
        json!({"name": "Great Model (Free)", "access_tier": "paid"}),
        json!({"access_tier": "Free"}),
        json!({"pricing": {}}),
        json!({"pricing": {"prompt": "0"}}),
        json!({"pricing": {"output": 0}}),
        json!({"access_tier": "free", "pricing": null}),
        json!({"access_tier": "free", "pricing": "free"}),
        json!({"access_tier": "free",
            "pricing": {"unit": "per_image", "input": 0, "output": 0}}),
    ] {
        assert!(!one(entry.clone()).free, "{entry}");
    }
    let body = br#"{"data":[{"id":"a/b:free"}]}"#;
    assert!(!parse(body).expect("a list")["a/b:free"].free);
}

#[test]
fn another_access_tier_or_a_minimum_plan_is_not_free() {
    let zero = || per_token("0", "0");
    for (name, value) in [
        ("access_tier", json!("paid")),
        ("access_tier", json!("premium")),
        ("access_tier", json!("")),
        ("access_tier", json!(null)),
        ("access_tier", json!(["free"])),
        ("min_plan_usd", json!(10)),
        ("min_plan_usd", json!(0.01)),
        ("min_plan_usd", json!(-1)),
        ("min_plan_usd", json!("0")),
        ("min_plan_usd", json!(null)),
        ("min_plan_usd", json!([])),
    ] {
        let mut entry = zero();
        entry[name] = value.clone();
        assert!(!one(entry).free, "{name} {value}");
        let mut entry = json!({"access_tier": "free"});
        entry[name] = value.clone();
        assert!(!one(entry).free, "{name} {value}");
    }
}

#[test]
fn only_text_output_can_be_free() {
    for modalities in [
        json!(["text", "audio"]),
        json!(["image"]),
        json!([]),
        json!("text"),
        json!(null),
    ] {
        let mut entry = per_token("0", "0");
        entry["architecture"] = json!({ "output_modalities": modalities });
        assert!(!one(entry).free, "{modalities}");
        let mut entry = per_token("0", "0");
        entry["output_modalities"] = modalities.clone();
        assert!(!one(entry).free, "{modalities}");
    }
}

#[test]
fn prices_are_for_one_million_tokens() {
    let entry = json!({"pricing": {"unit": "per_1m_tokens", "input": 0.5, "output": 2,
        "cache_read": 0.05, "cache_write": 0.6}});
    let model = one(entry);
    assert_eq!(
        (
            model.input,
            model.output,
            model.cache_read,
            model.cache_write
        ),
        (Some(0.5), Some(2.0), Some(0.05), Some(0.6))
    );
    let entry = json!({"pricing": {"prompt": "0.000002", "completion": "0.00001",
        "input_cache_read": "0.0000002", "input_cache_write": "-1"}});
    let model = one(entry);
    let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-9);
    assert!(near(model.input, 2.0) && near(model.output, 10.0));
    assert!(near(model.cache_read, 0.2));
    assert_eq!(model.cache_write, None);
}

#[test]
fn a_price_of_an_unknown_scale_or_currency_is_not_kept() {
    for entry in [
        json!({"pricing": {"input": 1, "output": 1}}),
        json!({"pricing": {"unit": "per_1k_tokens", "input": 1, "output": 1}}),
        json!({"pricing": {"unit": "per_1m_tokens", "currency": "EUR", "input": 1, "output": 1}}),
        json!({"pricing": {"prompt": "-1", "completion": "-1"}}),
        json!({"pricing": {"prompt": "1e308", "completion": "1e308"}}),
    ] {
        let model = one(entry.clone());
        assert_eq!((model.input, model.output), (None, None), "{entry}");
    }
}

#[test]
fn a_bad_id_skips_the_model() {
    let long = "x".repeat(201);
    let body = json!({"data": [
        {"id": ""}, {"id": long}, {"id": "has space"}, {"id": "tab\t"}, {"id": "caf\u{e9}"},
        {"id": 7}, {}, 4, {"id": "y".repeat(200)}, {"id": "ok/model:1"},
    ]});
    let models = parse(body.to_string().as_bytes()).expect("a list");
    let ids: Vec<_> = models.keys().cloned().collect();
    assert_eq!(ids, ["ok/model:1".to_owned(), "y".repeat(200)]);
}

#[test]
fn a_list_has_a_limit_and_a_repeated_id_fails_closed() {
    let data: Vec<_> = (0..MAX_MODELS + 5)
        .map(|n| json!({"id": format!("m{n}")}))
        .collect();
    let body = json!({ "data": data }).to_string();
    assert_eq!(parse(body.as_bytes()).expect("a list").len(), MAX_MODELS);

    let body = json!({"data": [
        {"id": "m", "access_tier": "free"},
        {"id": "m", "pricing": {"prompt": "1", "completion": "1"}},
        {"id": "m", "access_tier": "free"},
    ]});
    let models = parse(body.to_string().as_bytes()).expect("a list");
    assert_eq!(models["m"], Model::default());
}

#[test]
fn a_reply_that_is_no_model_list_is_refused() {
    for body in [
        "",
        "<html>",
        "[]",
        "{}",
        r#"{"data":{}}"#,
        r#"{"data":[]}"#,
        r#"{"data":[{"id":""}]}"#,
    ] {
        assert!(parse(body.as_bytes()).is_none(), "{body}");
    }
}
