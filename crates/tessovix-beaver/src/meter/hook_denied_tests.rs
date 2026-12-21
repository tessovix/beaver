//! Tool failures that a hook caused are counted apart from other failures.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::render::{to_json, to_text};
use super::summary::summarize;
use super::tests::{collect, tool_result, tool_use};
use crate::price::Prices;

const DENIAL: &str = "PreToolUse:Edit hook error: [gate]: invented reason text";

fn lines() -> Vec<Value> {
    vec![
        tool_use("s1", "t1", "Edit"),
        tool_use("s1", "t2", "Edit"),
        tool_use("s1", "t3", "Write"),
        tool_use("s1", "t4", "Write"),
        tool_use("s1", "t5", "Bash"),
        tool_result("s1", "t1", true, json!(DENIAL)),
        tool_result("s1", "t2", true, json!([{"type": "text", "text": DENIAL}])),
        tool_result(
            "s1",
            "t3",
            true,
            json!("PreToolUse:Write hook error: [gate]: no"),
        ),
        tool_result("s1", "t4", true, json!("File not found")),
        tool_result(
            "s1",
            "t5",
            false,
            json!("PreToolUse:Bash hook error: not an error"),
        ),
    ]
}

#[test]
fn denials_are_apart_from_other_failures() {
    let s = summarize(&collect(&lines()), &Prices::default());
    let row = |name: &str| s.tools.iter().find(|t| t.name == name).unwrap();
    assert_eq!((row("Edit").errors, row("Edit").hook_denied), (Some(0), 2));
    assert_eq!(
        (row("Write").errors, row("Write").hook_denied),
        (Some(1), 1)
    );
    assert_eq!((row("Bash").errors, row("Bash").hook_denied), (Some(0), 0));
    assert_eq!(s.hook_denied_calls, 3);
}

#[test]
fn text_and_json_show_the_count_and_no_error_text() {
    let s = summarize(&collect(&lines()), &Prices::default());
    let text = to_text(&s, &TimeZone::UTC);
    assert!(text.contains("calls blocked by a hook: 3 (Edit 2, Write 1)"));
    let json = to_json(&s).unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["hook_denied_calls"], 3);
    assert!(value["tools"][0]["hook_denied"].as_u64().is_some());
    for secret in ["invented reason", "gate", "File not found"] {
        assert!(!text.contains(secret) && !json.contains(secret), "{secret}");
    }
}

#[test]
fn no_denial_prints_no_line() {
    let s = summarize(
        &collect(&[tool_result("s1", "t1", true, json!("boom"))]),
        &Prices::default(),
    );
    assert!(!to_text(&s, &TimeZone::UTC).contains("blocked by a hook"));
    let value: Value = serde_json::from_str(&to_json(&s).unwrap()).unwrap();
    assert!(value.get("hook_denied_calls").is_none());
    assert!(value["route_shadow"].is_null());
}
