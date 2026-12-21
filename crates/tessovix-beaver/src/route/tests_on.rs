#![allow(clippy::unwrap_used, reason = "test code")]
//! Mode `on`: the gate, the output of the hook, and the record. All data here is invented.

use serde_json::{Value, json};

use super::tests::{Dir, input, run_with};
use super::*;
use crate::settings::{Settings, settings_path};

fn settings_with(dir: &Dir, mode: RouteMode) -> std::path::PathBuf {
    let path = settings_path(&dir.0);
    let mut settings = Settings::default();
    settings.saver.route = mode;
    settings.save(&path).unwrap();
    path
}

fn fill(dir: &Dir, count: usize) {
    let event = RouteEvent::new(
        1,
        "h".into(),
        "Plan",
        TaskKind::Design,
        None,
        Advice::KeepMain,
    );
    for _ in 0..count {
        append_route(&dir.file(), &event).unwrap();
    }
}

fn call(permission_mode: Option<&str>, model: Option<&str>) -> String {
    let mut tool_input = json!({"description": "Find the callers", "prompt": "List each call.",
        "subagent_type": "general-purpose", "run_in_background": true, "extra": {"a": [1, 2]}});
    if let Some(model) = model {
        tool_input["model"] = json!(model);
    }
    let mut value = json!({"session_id": "s1", "tool_name": "Agent", "tool_input": tool_input});
    if let Some(mode) = permission_mode {
        value["permission_mode"] = json!(mode);
    }
    value.to_string()
}

fn on_run(stdin: &str, records: usize) -> (String, Dir) {
    let dir = Dir::new();
    fill(&dir, records);
    let path = settings_with(&dir, RouteMode::On);
    let out = run_with(&dir, stdin.as_bytes(), Some(path), None);
    (out, dir)
}

#[test]
fn gate_needs_enough_records() {
    assert_eq!(
        RouteMode::On.check_gate(MIN_SHADOW_RECORDS - 1),
        Err(RouteModeError::TooFewRecords {
            found: MIN_SHADOW_RECORDS - 1
        })
    );
    assert_eq!(
        RouteMode::On.check_gate(MIN_SHADOW_RECORDS),
        Ok(RouteMode::On)
    );
    assert_eq!(RouteMode::Off.check_gate(0), Ok(RouteMode::Off));
    let message = RouteMode::On.check_gate(7).unwrap_err().to_string();
    assert!(message.contains("30") && message.contains('7'), "{message}");
}

#[test]
fn output_shape_and_fields() {
    let (out, dir) = on_run(&call(Some("default"), None), MIN_SHADOW_RECORDS);
    let value: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(out.lines().count(), 1);
    let hook = &value["hookSpecificOutput"];
    assert_eq!(hook["hookEventName"], "PreToolUse");
    assert!(hook.get("permissionDecision").is_none());
    let mut expected: Value =
        serde_json::from_str::<Value>(&call(None, None)).unwrap()["tool_input"].clone();
    expected["model"] = json!("haiku");
    assert_eq!(hook["updatedInput"], expected);
    let events = read_route(&dir.file());
    assert_eq!(events.last().unwrap().routed, Some(true));
}

#[test]
fn permission_mode_rules() {
    for mode in ["auto", "bypassPermissions", "acceptEdits", "dontAsk"] {
        let (out, _dir) = on_run(&call(Some(mode), None), MIN_SHADOW_RECORDS);
        let value: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(
            value["hookSpecificOutput"]["permissionDecision"], "allow",
            "{mode}"
        );
    }
    for mode in [Some("default"), Some("plan"), Some("odd"), Some(""), None] {
        let (out, _dir) = on_run(&call(mode, None), MIN_SHADOW_RECORDS);
        let value: Value = serde_json::from_str(out.trim()).unwrap();
        assert!(
            value["hookSpecificOutput"]
                .get("permissionDecision")
                .is_none(),
            "{mode:?}"
        );
    }
}

#[test]
fn caller_model_sonnet_goes_to_haiku_but_others_stay() {
    let (out, _dir) = on_run(&call(None, Some("sonnet")), MIN_SHADOW_RECORDS);
    let value: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(
        value["hookSpecificOutput"]["updatedInput"]["model"],
        "haiku"
    );
    for model in ["haiku", "opus", "fable"] {
        let (out, dir) = on_run(&call(None, Some(model)), MIN_SHADOW_RECORDS);
        assert!(out.is_empty(), "{model}");
        assert_eq!(read_route(&dir.file()).last().unwrap().routed, Some(false));
    }
}

#[test]
fn on_without_enough_records_acts_as_shadow() {
    let (out, dir) = on_run(&call(Some("auto"), None), MIN_SHADOW_RECORDS - 1);
    assert!(out.is_empty());
    assert_eq!(read_route(&dir.file()).last().unwrap().routed, None);
}

#[test]
fn shadow_and_off_print_nothing() {
    for mode in [RouteMode::Shadow, RouteMode::Off] {
        let dir = Dir::new();
        fill(&dir, MIN_SHADOW_RECORDS);
        let path = settings_with(&dir, mode);
        let out = run_with(&dir, call(Some("auto"), None).as_bytes(), Some(path), None);
        assert!(out.is_empty(), "{mode:?}");
    }
    assert!(run_with(&Dir::new(), input().as_bytes(), None, None).is_empty());
}

#[test]
fn variable_forces_off() {
    let dir = Dir::new();
    fill(&dir, MIN_SHADOW_RECORDS);
    let path = settings_with(&dir, RouteMode::On);
    let out = run_with(
        &dir,
        call(Some("auto"), None).as_bytes(),
        Some(path),
        Some("0"),
    );
    assert!(out.is_empty());
    assert_eq!(read_route(&dir.file()).len(), MIN_SHADOW_RECORDS);
}

#[test]
fn garbage_prints_nothing() {
    let dir = Dir::new();
    fill(&dir, MIN_SHADOW_RECORDS);
    let path = settings_with(&dir, RouteMode::On);
    let wrong_types = json!({"session_id": 5, "tool_input": "x"}).to_string();
    let cases: [&[u8]; 5] = [b"", b"garbage", b"{}", b"\xff\xfe", wrong_types.as_bytes()];
    for case in cases {
        assert!(run_with(&dir, case, Some(path.clone()), None).is_empty());
    }
    assert_eq!(read_route(&dir.file()).len(), MIN_SHADOW_RECORDS);
}

#[test]
fn old_records_without_routed_still_load() {
    let line = r#"{"ts_ms":1,"session":"h","agent":"Plan","kind":"design","explicit_model":null,"advised":"keep_main"}"#;
    let dir = Dir::new();
    std::fs::create_dir_all(dir.data()).unwrap();
    std::fs::write(dir.file(), format!("{line}\n")).unwrap();
    assert_eq!(read_route(&dir.file())[0].routed, None);
}

#[test]
fn on_mode_prints_nothing_for_a_custom_agent() {
    let stdin = call(Some("auto"), Some("sonnet")).replace("general-purpose", "my-private-agent");
    let (out, dir) = on_run(&stdin, MIN_SHADOW_RECORDS);
    assert!(out.is_empty());
    let last = read_route(&dir.file()).pop().unwrap();
    assert_eq!(last.kind, TaskKind::Search);
    assert_eq!(last.advised, Advice::KeepMain);
    assert_eq!(last.routed, Some(false));
}
