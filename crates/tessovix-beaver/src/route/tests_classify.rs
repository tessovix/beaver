#![allow(clippy::unwrap_used, reason = "test code")]
//! The classifier v2: a labeled table of invented calls.

use serde_json::json;

use super::tests::{Dir, run_with};
use super::*;

fn kind_of(description: &str, prompt: &str, background: bool) -> TaskKind {
    classify(&TaskInput {
        description,
        prompt,
        subagent_type: "general-purpose",
        run_in_background: background,
    })
}

#[test]
fn long_prompt_is_not_mechanical() {
    let long = format!("Find the files. {}", "More detail. ".repeat(200));
    assert_eq!(kind_of("Find the files", &long, false), TaskKind::Other);
    assert_eq!(kind_of("Find the files", "Short.", false), TaskKind::Search);
    let medium = format!("List the files. {}", "x ".repeat(450));
    assert_eq!(kind_of("List files", &medium, false), TaskKind::Search);
    assert_eq!(kind_of("List files", &medium, true), TaskKind::Other);
}

#[test]
fn only_the_head_of_the_prompt_counts() {
    let late = format!("{}audit", "word ".repeat(80));
    assert_eq!(kind_of("Do it", &late, false), TaskKind::Other);
    assert_eq!(kind_of("Do it", "audit the code", false), TaskKind::Review);
}

#[test]
fn stored_event_has_no_prompt_text() {
    let dir = Dir::new();
    let marker = "PROMPT-MARKER-9f31";
    let input = json!({"session_id": "s1", "tool_name": "Agent", "tool_input": {
        "description": "Find DESC-MARKER-1c", "prompt": format!("List files {marker}"),
        "subagent_type": "my-private-agent", "run_in_background": true}})
    .to_string();
    run_with(&dir, input.as_bytes(), None, None);
    let text = std::fs::read_to_string(dir.file()).unwrap();
    for word in [marker, "DESC-MARKER", "my-private-agent", "List files"] {
        assert!(!text.contains(word), "{word}");
    }
    assert_eq!(read_route(&dir.file())[0].kind, TaskKind::Search);
}
