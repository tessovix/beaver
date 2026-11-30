//! Costs, groups and the printed output. All data here is invented.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::render::{to_json, to_text};
use super::rows::Summary;
use super::summary::summarize;
use super::tests::{assistant, collect, tool_result, tool_use, usage, user};
use crate::price::Prices;

const SECRET: &str = "SECRET-MARKER-7f3a";

fn summary(lines: &[Value]) -> Summary {
    summarize(&collect(lines), &Prices::default())
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn million() -> Value {
    json!({"input_tokens": 1_000_000, "cache_read_input_tokens": 1_000_000,
        "output_tokens": 1_000_000,
        "cache_creation": {"ephemeral_5m_input_tokens": 1_000_000,
                           "ephemeral_1h_input_tokens": 1_000_000}})
}

#[test]
fn each_token_type_has_its_price() {
    // Sonnet 4: input 3, cache read 0.30, 5 minute write 3.75, output 15.
    let s = summary(&[assistant("s1", "m1", "claude-sonnet-4", million())]);
    let costs: Vec<f64> = s.token_types.iter().map(|t| t.cost_usd).collect();
    let want = [3.0, 3.75, 6.0, 0.30, 15.0];
    assert!(
        costs.iter().zip(want).all(|(a, b)| close(*a, b)),
        "{costs:?}"
    );
    assert!(close(s.totals.cost_usd, 28.05));
    assert!(close(s.token_types[0].token_share, 0.2));
    assert!(close(s.token_types[4].cost_share, 15.0 / 28.05));
    // Cache read over input + both writes + cache read.
    assert!(close(s.cache_hit_share, 0.25));
}

#[test]
fn each_haiku_5_request_has_the_price_of_its_own_prompt_length() {
    // Two requests of 60k tokens stay in the low tier. One of 120k does not.
    let model = "claude-haiku-5-5";
    let s = summary(&[
        assistant("s1", "m1", model, usage(60_000, 0)),
        assistant("s1", "m2", model, usage(60_000, 0)),
        assistant("s1", "m3", model, usage(120_000, 0)),
    ]);
    let want = (120_000.0 * 0.10 + 120_000.0 * 0.50) / 1e6;
    assert!(close(s.totals.cost_usd, want), "{}", s.totals.cost_usd);
}

#[test]
fn an_unknown_model_has_tokens_and_no_cost() {
    let s = summary(&[assistant("s1", "m1", "mystery-1", usage(100, 20))]);
    assert_eq!(s.unpriced_models, ["mystery-1"]);
    assert_eq!(s.models[0].group.tokens, 120);
    assert_eq!(s.models[0].group.cost_usd, None);
    assert_eq!(s.top_sessions[0].cost_usd, None);
    assert!(close(s.totals.cost_usd, 0.0));
    assert!(close(s.token_types[0].cost_share, 0.0));
    let text = to_text(&s, &TimeZone::UTC);
    assert!(text.contains("no price: mystery-1"), "{text}");
}

#[test]
fn subagent_requests_count_in_their_session() {
    let mut side = assistant("session-abcdefgh", "m2", "claude-sonnet-4", usage(30, 0));
    side["isSidechain"] = json!(true);
    let s = summary(&[
        user("session-abcdefgh", json!("go")),
        assistant("session-abcdefgh", "m1", "claude-sonnet-4", usage(10, 0)),
        side,
    ]);
    assert_eq!((s.totals.sessions, s.totals.requests), (1, 2));
    assert_eq!(s.totals.user_prompts, 1);
    assert_eq!((s.main.requests, s.main.tokens), (1, 10));
    assert_eq!((s.subagents.requests, s.subagents.tokens), (1, 30));
    let top = &s.top_sessions[0];
    assert_eq!(top.session, "session-");
    assert_eq!((top.requests, top.prompts), (2, 1));
    assert_eq!(top.mean_prompt_tokens, 20);
}

#[test]
fn only_ten_sessions_with_the_highest_cost_show() {
    let lines: Vec<Value> = (1..=12)
        .map(|n| {
            assistant(
                &format!("{n:02}-session"),
                &format!("m{n}"),
                "claude-sonnet-4",
                usage(n * 1000, 0),
            )
        })
        .collect();
    let s = summary(&lines);
    assert_eq!(s.totals.sessions, 12);
    assert_eq!(s.top_sessions.len(), 10);
    assert_eq!(s.top_sessions[0].session, "12-sessi");
    assert_eq!(s.top_sessions[9].session, "03-sessi");
}

#[test]
fn tools_show_calls_errors_and_estimated_tokens() {
    let s = summary(&[
        tool_use("s1", "t1", "Bash"),
        tool_use("s1", "t2", "Bash"),
        tool_result("s1", "t1", true, json!("x".repeat(400))),
        tool_result("s1", "t2", false, json!("x".repeat(40))),
        tool_result("s1", "t3", false, json!("abcd")),
    ]);
    let rows: Vec<_> = s
        .tools
        .iter()
        .map(|t| (t.name.as_str(), t.calls, t.errors, t.est_result_tokens))
        .collect();
    assert_eq!(
        rows,
        [("Bash", 2, Some(1), 110), ("unknown", 0, Some(0), 1)]
    );
}

#[test]
fn no_content_and_no_path_reach_the_output() {
    let mut call = tool_use("s1", "t1", "Bash");
    call["message"]["content"][0]["input"] = json!({"command": SECRET, "file_path": SECRET});
    let mut lines = vec![
        user("s1", json!(SECRET)),
        user("s1", json!([{"type": "text", "text": SECRET}])),
        assistant("s1", "m1", "claude-sonnet-4", usage(1, 1)),
        call,
        tool_result("s1", "t1", true, json!(SECRET)),
        tool_result("s1", "t2", true, json!([{"type": "text", "text": SECRET}])),
    ];
    for line in &mut lines {
        line["cwd"] = json!(format!("/home/{SECRET}"));
        line["toolUseResult"] = json!({"filePath": SECRET});
    }
    let s = summary(&lines);
    assert_eq!(s.totals.requests, 1);
    assert!(!to_text(&s, &TimeZone::UTC).contains(SECRET));
    assert!(!to_json(&s).unwrap().contains(SECRET));
}

#[test]
fn json_and_text_hold_the_same_totals() {
    let s = summary(&[assistant("s1", "m1", "claude-sonnet-4", million())]);
    let json: Value = serde_json::from_str(&to_json(&s).unwrap()).unwrap();
    assert_eq!(json["totals"]["requests"], 1);
    assert_eq!(json["token_types"][2]["name"], "1 h write");
    assert_eq!(json["models"][0]["model"], "claude-sonnet-4");
    assert_eq!(json["entry_cap_reached"], false);
    assert!(json["note"].as_str().unwrap().contains("estimates"));
    let text = to_text(&s, &TimeZone::UTC);
    for part in [
        "sessions: 1",
        "requests: 1",
        "cost: $28.0500",
        "cache hit share: 25.0%",
        "1 h write",
        "claude-sonnet-4",
        "subagents",
        "failure loops: 0",
        "files read: 1",
        "skipped lines: 0",
        "estimates",
    ] {
        assert!(text.contains(part), "{part} not in {text}");
    }
    assert!(!text.contains("limit"), "{text}");
}

#[test]
fn empty_logs_give_zeros() {
    let s = summary(&[]);
    assert_eq!((s.totals.sessions, s.totals.requests), (0, 0));
    assert!(close(s.cache_hit_share, 0.0));
    assert!(to_text(&s, &TimeZone::UTC).contains("requests: 0"));
}

/// One request for each usage, all of one model.
fn requests(usages: &[Value]) -> Vec<Value> {
    (0..)
        .zip(usages)
        .map(|(n, u)| assistant("s1", &format!("m{n}"), "claude-sonnet-4", u.clone()))
        .collect()
}

#[test]
fn requests_with_another_speed_have_a_note_and_the_list_price() {
    let s = summary(&requests(&[
        json!({"input_tokens": 1_000_000, "speed": "fast"}),
        json!({"input_tokens": 1_000_000, "speed": "standard"}),
        json!({"input_tokens": 1_000_000, "speed": null}),
        json!({"input_tokens": 1_000_000}),
    ]));
    assert_eq!(s.non_standard_speed_requests, 1);
    assert!(close(s.totals.cost_usd, 12.0));
    let text = to_text(&s, &TimeZone::UTC);
    assert!(text.contains("non-standard speed: 1."), "{text}");
    assert!(!text.contains("iteration"), "{text}");
}

#[test]
fn requests_with_many_iterations_have_a_note_and_the_top_counters() {
    let part = json!({"input_tokens": 500, "output_tokens": 500});
    let s = summary(&requests(&[
        json!({"input_tokens": 7, "iterations": [part, part]}),
        json!({"input_tokens": 1, "iterations": [part]}),
        json!({"input_tokens": 1, "iterations": []}),
    ]));
    assert_eq!(s.multi_iteration_requests, 1);
    assert_eq!(s.models[0].group.tokens, 9);
    let text = to_text(&s, &TimeZone::UTC);
    assert!(text.contains("more than 1 iteration: 1."), "{text}");
    assert!(!text.contains("speed"), "{text}");
}

#[test]
fn a_deepseek_model_in_a_log_with_no_seller_has_no_price_and_a_note() {
    let s = summary(&[assistant("s1", "m1", "deepseek-v4-pro", usage(100, 20))]);
    assert_eq!(s.unpriced_models, ["deepseek-v4-pro"]);
    assert_eq!(s.models[0].group.cost_usd, None);
    let note = "No DeepSeek API seller is known for a DeepSeek model with no price. \
                You can set its price in prices.json.";
    assert_eq!(s.seller_note, Some(note));
    assert!(to_text(&s, &TimeZone::UTC).contains(&format!("NOTE: {note}\n")));
    // A price of the user removes the note.
    let json = r#"{"deepseek-v4-pro":{"input":1,"cache_read":1,"cache_write":1,"output":1}}"#;
    let prices = Prices::with_overrides(json).unwrap();
    let lines = [assistant(
        "s1",
        "m1",
        "deepseek-v4-pro",
        usage(1_000_000, 0),
    )];
    let s = summarize(&collect(&lines), &prices);
    assert!(close(s.totals.cost_usd, 1.0));
    assert_eq!(s.seller_note, None);
}

#[test]
fn a_different_model_with_no_price_has_no_seller_note() {
    let s = summary(&[assistant("s1", "m1", "mystery-1", usage(100, 20))]);
    assert_eq!(s.seller_note, None);
    assert!(!to_text(&s, &TimeZone::UTC).contains("DeepSeek API"));
}
