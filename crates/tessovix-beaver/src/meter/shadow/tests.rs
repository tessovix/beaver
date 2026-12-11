//! The shadow of the subagent saver. All data here is invented. Expected USD values come from
//! the list prices of the table, by hand, and not from the code.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::super::render::{to_json, to_text};
use super::super::rows::Summary;
use super::super::summary::summarize;
use super::super::tests::{assistant, collect};
use super::{HINT_MIN_SHARE, HINT_MIN_USD, SHADOW_HINT, hint_for, shadow_with};
use crate::price::Prices;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn summary(lines: &[Value]) -> Summary {
    summarize(&collect(lines), &Prices::default())
}

/// A request of a subagent.
fn side(id: &str, model: &str, usage: Value) -> Value {
    let mut line = assistant("s1", id, model, usage);
    line["isSidechain"] = json!(true);
    line
}

fn opus_usage() -> Value {
    json!({"input_tokens": 100_000, "cache_read_input_tokens": 200_000, "output_tokens": 50_000,
        "cache_creation": {"ephemeral_5m_input_tokens": 10_000,
                           "ephemeral_1h_input_tokens": 20_000}})
}

/// Two requests with a shadow: opus 5 and sonnet 5.
fn fixture() -> Vec<Value> {
    vec![
        side("m1", "claude-opus-5-5", opus_usage()),
        side(
            "m2",
            "claude-sonnet-5-5",
            json!({"input_tokens": 50_000, "output_tokens": 10_000}),
        ),
    ]
}

#[test]
fn the_shadow_costs_come_from_the_list_prices() {
    // Request 1, opus 5 (USD per million: input 4, 5 minute write 5, 1 hour write 8, read 0.20,
    // output 20): 100k*4 + 10k*5 + 20k*8 + 200k*0.20 + 50k*20
    //   = 0.40 + 0.05 + 0.16 + 0.04 + 1.00 = 1.65.
    // The same tokens on sonnet 5 (input 2, 5 minute write 2.5, 1 hour write 4, read 0.10,
    // output 10): 0.20 + 0.025 + 0.08 + 0.02 + 0.50 = 0.825.
    // Request 2, sonnet 5: 50k*2 + 10k*10 = 0.10 + 0.10 = 0.20.
    // On haiku 5 (input 0.10, output 0.50, prompt under 100k): 0.005 + 0.005 = 0.01.
    let s = summary(&fixture());
    let shadow = s.subagent_shadow.as_ref().expect("shadow");
    assert_eq!(shadow.rows.len(), 2);
    let opus = &shadow.rows[0];
    assert_eq!(
        (opus.from.as_str(), opus.to),
        ("claude-opus-5-5", "claude-sonnet-5-5")
    );
    assert!(close(opus.actual_usd, 1.65), "{opus:?}");
    assert!(close(opus.shadow_usd, 0.825), "{opus:?}");
    assert!(close(opus.difference_usd, 0.825));
    let sonnet = &shadow.rows[1];
    assert_eq!(
        (sonnet.from.as_str(), sonnet.to),
        ("claude-sonnet-5-5", "claude-haiku-5-5")
    );
    assert!(close(sonnet.actual_usd, 0.20), "{sonnet:?}");
    assert!(close(sonnet.shadow_usd, 0.01), "{sonnet:?}");
    assert_eq!(shadow.requests, 2);
    assert!(close(shadow.actual_usd, 1.85));
    assert!(close(shadow.shadow_usd, 0.835));
    assert!(close(shadow.difference_usd, 1.015));
    assert_eq!(shadow.skipped_requests, 0);
    assert_eq!(s.shadow_difference().map(|(_, n)| n), Some(2));
}

#[test]
fn the_one_hour_write_uses_the_one_hour_rate() {
    // 1M tokens of 1 hour write on opus 5: 1M * 8 / 1M = 8.00. On sonnet 5: 4.00.
    let usage = json!({"cache_creation": {"ephemeral_1h_input_tokens": 1_000_000}});
    let s = summary(&[side("m1", "claude-opus-5-5", usage)]);
    let shadow = s.subagent_shadow.expect("shadow");
    assert!(close(shadow.actual_usd, 8.0), "{}", shadow.actual_usd);
    assert!(close(shadow.shadow_usd, 4.0), "{}", shadow.shadow_usd);
}

#[test]
fn haiku_and_main_requests_have_no_row() {
    let usage = json!({"input_tokens": 1000, "output_tokens": 1000});
    let main = assistant("s1", "m1", "claude-opus-5-5", usage.clone());
    let haiku = side("m2", "claude-haiku-5-5", usage.clone());
    let other = side("m3", "gpt-5.4", usage);
    assert!(summary(&[main, haiku, other]).subagent_shadow.is_none());
}

#[test]
fn a_main_request_does_not_change_the_shadow() {
    let mut lines = fixture();
    lines.push(assistant("s1", "m9", "claude-opus-5-5", opus_usage()));
    let shadow = summary(&lines).subagent_shadow.expect("shadow");
    assert_eq!(shadow.requests, 2);
    assert!(close(shadow.difference_usd, 1.015));
}

#[test]
fn a_request_with_no_target_price_is_skipped_and_not_summed() {
    let records = collect(&[
        side("m1", "claude-opus-5-5", opus_usage()),
        side("m2", "claude-sonnet-5-5", opus_usage()),
    ]);
    let targets = [("opus", "no-such-model"), ("sonnet", "claude-haiku-5-5")];
    let shadow = shadow_with(&records, &Prices::default(), &targets).expect("shadow");
    assert_eq!((shadow.requests, shadow.skipped_requests), (1, 1));
    assert_eq!(shadow.rows.len(), 1);
    assert_eq!(shadow.rows[0].from, "claude-sonnet-5-5");
}

#[test]
fn only_skipped_requests_still_give_a_shadow() {
    let records = collect(&[side("m1", "claude-opus-5-5", opus_usage())]);
    let targets = [("opus", "no-such-model")];
    let shadow = shadow_with(&records, &Prices::default(), &targets).expect("shadow");
    assert_eq!((shadow.requests, shadow.skipped_requests), (0, 1));
    assert!(shadow.rows.is_empty());
    assert!(close(shadow.difference_usd, 0.0));
}

#[test]
fn the_text_and_the_json_show_the_shadow_and_the_note() {
    let s = summary(&fixture());
    let text = to_text(&s, &TimeZone::UTC);
    assert!(
        text.contains("claude-opus-5-5 -> claude-sonnet-5-5"),
        "{text}"
    );
    assert!(text.contains("Shadow only. Nothing was changed."), "{text}");
    let json: Value = serde_json::from_str(&to_json(&s).expect("json")).expect("parse");
    let shadow = &json["subagent_shadow"];
    assert_eq!(shadow["rows"].as_array().map(Vec::len), Some(2));
    assert!(close(
        shadow["difference_usd"].as_f64().expect("number"),
        1.015
    ));
    assert!(
        shadow["note"]
            .as_str()
            .is_some_and(|n| n.starts_with("Shadow only."))
    );
    let none = summary(&[assistant("s1", "m1", "claude-opus-5-5", opus_usage())]);
    let json: Value = serde_json::from_str(&to_json(&none).expect("json")).expect("parse");
    assert!(json.get("subagent_shadow").is_none());
}

#[test]
fn the_hint_needs_1_usd_and_10_percent_of_the_period_cost() {
    assert_eq!(hint_for(HINT_MIN_USD, 10.0), Some(SHADOW_HINT));
    assert_eq!(hint_for(HINT_MIN_USD - 0.01, 1.0), None);
    // 10% of 20 USD is 2 USD.
    assert_eq!(hint_for(2.0, 20.0), Some(SHADOW_HINT));
    assert_eq!(hint_for(1.99, 20.0), None);
    assert_eq!(hint_for(1.0, 0.0), Some(SHADOW_HINT));
    assert!(close(HINT_MIN_SHARE, 0.10));
    // A negative difference never gives the hint.
    assert_eq!(hint_for(-5.0, 10.0), None);
}

#[test]
fn the_hint_shows_in_the_text_and_the_json_for_a_large_difference() {
    let s = summary(&fixture());
    assert_eq!(s.shadow_hint(), Some(SHADOW_HINT));
    let text = to_text(&s, &TimeZone::UTC);
    assert!(text.contains(&format!("HINT: {SHADOW_HINT}")), "{text}");
    assert!(text.contains("CLAUDE_CODE_SUBAGENT_MODEL sets their default model"));
    let json: Value = serde_json::from_str(&to_json(&s).expect("json")).expect("parse");
    assert_eq!(json["subagent_shadow"]["hint"], SHADOW_HINT);
}

#[test]
fn a_small_share_of_the_period_cost_gives_no_hint() {
    // Eight main requests of 1.65 USD each make the difference of 1.015 USD about 7.6% of 13.05.
    let mut lines = fixture();
    for n in 0..8 {
        lines.push(assistant(
            "s1",
            &format!("main{n}"),
            "claude-opus-5-5",
            opus_usage(),
        ));
    }
    let s = summary(&lines);
    assert_eq!(s.shadow_hint(), None);
    let text = to_text(&s, &TimeZone::UTC);
    assert!(!text.contains("HINT:"), "{text}");
    let json: Value = serde_json::from_str(&to_json(&s).expect("json")).expect("parse");
    assert!(json["subagent_shadow"].get("hint").is_none());
}
