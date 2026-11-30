//! The seller of a database row, and the cost at each seller. All data here is invented.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::tests::{TempDb, message, read, session};
use crate::meter::{summarize, to_text};
use crate::price::{Prices, Seller};

/// A reply of 1 million input tokens. The row time is in 1970, off-peak.
fn reply(provider: Option<&str>, cost: f64) -> String {
    let mut model = json!({"id": "deepseek-v4-pro"});
    if let Some(provider) = provider {
        model["providerID"] = json!(provider);
    }
    json!({"model": model, "tokens": {"input": 1_000_000}, "cost": cost}).to_string()
}

#[test]
fn a_row_names_its_seller_in_the_provider_id_of_the_model() {
    let (db, writer) = TempDb::new();
    session(&writer, "s", None, None, 0);
    let providers = [
        Some("deepseek"),
        Some("deepseek-official"),
        Some("alibaba-cn"),
        Some("openrouter"),
        None,
    ];
    for (seq, provider) in (1..).zip(providers) {
        let data = reply(provider, 0.0);
        message(&writer, &format!("m{seq}"), "s", "assistant", seq, &data);
    }
    let records = read(&db.path());
    let mut seen: Vec<_> = records.requests().map(|r| (r.ts_ms, r.seller)).collect();
    seen.sort_by_key(|row| row.0);
    let sellers: Vec<_> = seen.into_iter().map(|row| row.1).collect();
    let want = providers.map(|p| p.and_then(Seller::from_id));
    assert_eq!(sellers, want);
    assert!(want[0].is_some() && want[1].is_some());
}

#[test]
fn the_recorded_cost_counts_for_a_different_seller() {
    let (db, writer) = TempDb::new();
    session(&writer, "s", None, None, 0);
    // The DeepSeek API has a Beaver price, so its recorded cost does not count.
    message(
        &writer,
        "a",
        "s",
        "assistant",
        1,
        &reply(Some("deepseek"), 99.0),
    );
    message(
        &writer,
        "b",
        "s",
        "assistant",
        2,
        &reply(Some("openrouter"), 0.25),
    );
    let records = read(&db.path());
    let summary = summarize(&records, &Prices::default());
    let json: Value = serde_json::to_value(&summary).unwrap();
    // 0.66 + 0.25.
    let cost = json["totals"]["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.91).abs() < 1e-9, "{cost}");
    assert_eq!(json["recorded_cost_usd"], 0.25);
    assert_eq!(json["unpriced_models"], json!([]));
    assert!(json.get("seller_note").is_none());
    assert!(!to_text(&summary, &TimeZone::UTC).contains("DeepSeek"));
}

#[test]
fn a_different_seller_with_no_recorded_cost_has_no_price() {
    let (db, writer) = TempDb::new();
    session(&writer, "s", None, None, 0);
    message(
        &writer,
        "a",
        "s",
        "assistant",
        1,
        &reply(Some("alibaba-cn"), 0.0),
    );
    let records = read(&db.path());
    let summary = summarize(&records, &Prices::default());
    let json: Value = serde_json::to_value(&summary).unwrap();
    assert_eq!(json["unpriced_models"], json!(["deepseek-v4-pro"]));
    assert_eq!(json["models"][0]["cost_usd"], Value::Null);
}
