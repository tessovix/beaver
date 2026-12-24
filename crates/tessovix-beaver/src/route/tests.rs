#![allow(clippy::unwrap_used, reason = "test code")]
//! The route: the decision, the record, and the hook. All data here is invented.

use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::settings::{Settings, settings_path};

const PROMPT_MARKER: &str = "PROMPT-MARKER-5d2e";
const DESCRIPTION_MARKER: &str = "Find DESC-MARKER-77aa";
const SESSION_MARKER: &str = "SESSION-MARKER-31bc";

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("beaver-route-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn data(&self) -> PathBuf {
        self.0.join("data")
    }
    fn file(&self) -> PathBuf {
        route_path(&self.data())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn input() -> String {
    json!({"session_id": SESSION_MARKER, "cwd": "/x", "tool_name": "Agent",
        "tool_input": {"description": DESCRIPTION_MARKER, "prompt": PROMPT_MARKER,
            "subagent_type": "Explore", "run_in_background": false}})
    .to_string()
}

fn run_with(dir: &Dir, stdin: &[u8], settings: Option<PathBuf>, var: Option<&str>) -> Option<String> {
    let env = |name: &str| {
        (name == ROUTE_VAR)
            .then(|| var.map(str::to_owned))
            .flatten()
    };
    let host = Host {
        settings_file: settings,
        data_dir: Some(dir.data()),
        now_ms: 1_800_000_000_000,
        env: &env,
    };
    run(stdin, &host).output
}

#[test]
fn classify_table() {
    let rows = [
        ("Find the callers", "general-purpose", TaskKind::Search),
        ("Grep for errors", "", TaskKind::Search),
        ("look around", "Explore", TaskKind::Search),
        ("Summarize the log", "", TaskKind::Summary),
        ("Rename the function", "", TaskKind::Rename),
        ("Update the README", "", TaskKind::Docs),
        ("Add a comment", "", TaskKind::Docs),
        ("Write unit tests", "", TaskKind::Test),
        ("Security audit", "", TaskKind::Review),
        ("Review and find bugs", "", TaskKind::Review),
        ("Design the API and list files", "", TaskKind::Design),
        ("Do it", "Plan", TaskKind::Design),
        ("Fix the bug", "general-purpose", TaskKind::Other),
        ("Fix the latest bug", "general-purpose", TaskKind::Other),
        ("Explain the flow", "general-purpose", TaskKind::Other),
    ];
    for (description, agent, kind) in rows {
        assert_eq!(classify(description, agent), kind, "{description}");
    }
}

#[test]
fn advise_table() {
    let rows = [
        (TaskKind::Search, Advice::Haiku),
        (TaskKind::Summary, Advice::Haiku),
        (TaskKind::Rename, Advice::Haiku),
        (TaskKind::Docs, Advice::Haiku),
        (TaskKind::Test, Advice::Sonnet),
        (TaskKind::Review, Advice::KeepMain),
        (TaskKind::Design, Advice::KeepMain),
        (TaskKind::Other, Advice::KeepMain),
    ];
    for (kind, advice) in rows {
        assert_eq!(advise(kind, None), advice, "{kind:?}");
        assert_eq!(advise(kind, Some("opus")), Advice::KeepMain, "{kind:?}");
    }
}

#[test]
fn event_has_only_the_allowed_keys() {
    let event = RouteEvent::new(
        1,
        "h".into(),
        "my-agent",
        TaskKind::Search,
        Some("x"),
        Advice::Haiku,
    );
    let value = serde_json::to_value(&event).unwrap();
    let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "advised",
            "agent",
            "explicit_model",
            "kind",
            "session",
            "ts_ms"
        ]
    );
    assert_eq!(event.agent, "custom");
    assert_eq!(event.explicit_model.as_deref(), Some("other"));
    let known = RouteEvent::new(
        1,
        "h".into(),
        "Plan",
        TaskKind::Design,
        Some("opus"),
        Advice::KeepMain,
    );
    assert_eq!(known.agent, "Plan");
    assert_eq!(known.explicit_model.as_deref(), Some("opus"));
}

#[test]
fn hook_keeps_a_record_without_text() {
    let dir = Dir::new();
    run_with(&dir, input().as_bytes(), None, None);
    let text = std::fs::read_to_string(dir.file()).unwrap();
    assert_eq!(text.lines().count(), 1);
    for marker in [PROMPT_MARKER, DESCRIPTION_MARKER, SESSION_MARKER] {
        assert!(!text.contains(marker), "{marker}");
    }
    let events = read_route(&dir.file());
    assert_eq!(events[0].kind, TaskKind::Search);
    assert_eq!(events[0].advised, Advice::Haiku);
    assert_eq!(events[0].agent, "Explore");
    let summary = summarize_route(&events);
    assert_eq!(summary.by_kind["search"], 1);
    assert_eq!(summary.by_advice["haiku"], 1);
}

#[cfg(unix)]
#[test]
fn file_mode_is_private() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = Dir::new();
    run_with(&dir, input().as_bytes(), None, None);
    let mode = std::fs::metadata(dir.file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn bad_input_writes_nothing() {
    let dir = Dir::new();
    let huge = vec![b'{'; 2 * 1024 * 1024];
    let cases: [&[u8]; 5] = [b"", b"garbage", b"{}", b"{\"session_id\":\"s\"}", &huge];
    for case in cases {
        run_with(&dir, case, None, None);
    }
    assert!(!dir.file().exists());
}

#[test]
fn missing_data_dir_is_silent() {
    let env = |_: &str| None;
    let host = Host {
        settings_file: None,
        data_dir: None,
        now_ms: 1,
        env: &env,
    };
    assert!(run(input().as_bytes(), &host).output.is_none());
}

#[test]
fn off_mode_and_variable_write_nothing() {
    let dir = Dir::new();
    let path = settings_path(&dir.0);
    let mut settings = Settings::default();
    settings.saver.route = RouteMode::Off;
    settings.save(&path).unwrap();
    run_with(&dir, input().as_bytes(), Some(path), None);
    assert!(!dir.file().exists());
    run_with(&dir, input().as_bytes(), None, Some("0"));
    assert!(!dir.file().exists());
}

#[test]
fn full_file_gets_no_new_line() {
    let dir = Dir::new();
    std::fs::create_dir_all(dir.data()).unwrap();
    let full = vec![b'x'; usize::try_from(MAX_ROUTE_BYTES).unwrap()];
    std::fs::write(dir.file(), &full).unwrap();
    run_with(&dir, input().as_bytes(), None, None);
    assert_eq!(
        std::fs::metadata(dir.file()).unwrap().len(),
        MAX_ROUTE_BYTES
    );
}

/// The settings of a version before the route: the key `route` is missing.
fn old_text() -> String {
    let mut value = serde_json::to_value(Settings::default()).unwrap();
    let saver = value["saver"].as_object_mut().unwrap();
    assert!(saver.remove("route").is_some());
    value.to_string()
}

#[test]
fn old_settings_file_loads_with_shadow() {
    let dir = Dir::new();
    let path = settings_path(&dir.0);
    std::fs::write(&path, old_text()).unwrap();
    let settings = Settings::load(&path).unwrap();
    assert_eq!(settings.saver.route, RouteMode::Shadow);
}

#[test]
fn mode_names() {
    assert_eq!(RouteMode::parse("off"), Ok(RouteMode::Off));
    assert_eq!(RouteMode::parse("shadow"), Ok(RouteMode::Shadow));
    assert_eq!(RouteMode::parse("on"), Ok(RouteMode::On));
    assert_eq!(RouteMode::parse("ab"), Err(RouteModeError::Unknown));
}

#[test]
fn on_mode_outputs_model_override_for_search() {
    let dir = Dir::new();
    let path = settings_path(&dir.0);
    let mut settings = Settings::default();
    settings.saver.route = RouteMode::On;
    settings.save(&path).unwrap();
    let output = run_with(&dir, input().as_bytes(), Some(path), None);
    let output = output.expect("on mode should output JSON for a search task");
    let parsed: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(parsed["tool_input"]["model"], "haiku");
}

#[test]
fn on_mode_keeps_main_for_review() {
    let dir = Dir::new();
    let path = settings_path(&dir.0);
    let mut settings = Settings::default();
    settings.saver.route = RouteMode::On;
    settings.save(&path).unwrap();
    let review = json!({"session_id": SESSION_MARKER, "tool_name": "Agent",
        "tool_input": {"description": "Review this code", "subagent_type": "reviewer"}})
        .to_string();
    let output = run_with(&dir, review.as_bytes(), Some(path), None);
    assert!(output.is_none(), "review should keep the main model");
}

#[test]
fn on_mode_keeps_explicit_model() {
    let dir = Dir::new();
    let path = settings_path(&dir.0);
    let mut settings = Settings::default();
    settings.saver.route = RouteMode::On;
    settings.save(&path).unwrap();
    let explicit = json!({"session_id": SESSION_MARKER, "tool_name": "Agent",
        "tool_input": {"description": "Find files", "model": "opus"}})
        .to_string();
    let output = run_with(&dir, explicit.as_bytes(), Some(path), None);
    assert!(output.is_none(), "explicit model should be kept");
}

#[test]
fn shadow_mode_outputs_nothing() {
    let dir = Dir::new();
    let output = run_with(&dir, input().as_bytes(), None, None);
    assert!(output.is_none(), "shadow mode should output nothing");
}
