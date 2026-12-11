#![allow(clippy::unwrap_used, reason = "test code")]
//! Rules of the usage report. All data here is invented.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::bucket::{range, share};
use super::payload::{Delegation, Machine, Payload};
use super::savers::SaverFacts;
use super::view::View;
use super::week::iso_week;
use super::*;
use crate::meter::Source;
use crate::price::Prices;
use crate::settings::Settings;

const NOW: i64 = 1_796_428_800;

fn view(summary: &Value) -> View {
    serde_json::from_value(summary.clone()).unwrap()
}

fn payload_of(summary: &Value) -> Value {
    let machine = Machine {
        mcp_configured: 3,
        plugins_enabled: 2,
        delegation: Delegation {
            calls: 5,
            passed: 3,
            failed: 1,
        },
        savers: SaverFacts::default(),
    };
    serde_json::to_value(Payload::build(&view(summary), machine, NOW)).unwrap()
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

fn summary() -> Value {
    json!({
        "totals": {"requests": 10, "sessions": 2, "cost_usd": 12.5},
        "token_types": [
            {"name": "new input", "tokens": 1_500_000},
            {"name": "5 min write", "tokens": 100},
            {"name": "1 h write", "tokens": 100},
            {"name": "cache read", "tokens": 4_000_000},
            {"name": "output", "tokens": 0},
        ],
        "cache_hit_share": 0.45,
        "models": [
            {"model": "claude-sonnet-4-5-20250929", "requests": 6, "cost_usd": 1.0},
            {"model": "acme-secret-model", "requests": 3},
            {"model": "another-private-model", "requests": 1},
        ],
        "subagents": {"requests": 5},
        "tools": [
            {"name": "Bash", "calls": 7, "errors": 2},
            {"name": "mcp__acme-server__lookup", "calls": 4, "errors": 1},
            {"name": "MyCustomTool", "calls": 1, "errors": null},
        ],
        "failure_loops": 1,
        "startup": {"median_tokens": 20_000},
        "unused_mcp": {"servers": ["acme-server", "other-server"]},
    })
}

#[test]
fn the_payload_has_exactly_the_allowed_keys() {
    let payload = payload_of(&summary());
    assert_eq!(
        keys(&payload),
        [
            "agent",
            "arch",
            "beaver_version",
            "cache_hit_share",
            "delegation",
            "mcp_servers",
            "models",
            "os",
            "plugins_enabled",
            "savers",
            "schema",
            "startup_prompt_p50",
            "subagent_request_share",
            "tokens",
            "tools",
            "totals",
            "week"
        ]
    );
    assert_eq!(
        keys(&payload["totals"]),
        ["failure_loops", "requests", "sessions", "tool_failures"]
    );
    assert_eq!(
        keys(&payload["tokens"]),
        ["cache_read", "cache_write", "input", "output"]
    );
    assert_eq!(keys(&payload["mcp_servers"]), ["configured", "unused"]);
    assert_eq!(keys(&payload["delegation"]), ["calls", "failed", "passed"]);
    assert_eq!(keys(&payload["models"][0]), ["model", "requests"]);
    assert_eq!(keys(&payload["tools"][0]), ["calls", "failures", "tool"]);
}

#[test]
fn the_payload_holds_ranges_and_no_cost() {
    let payload = payload_of(&summary());
    assert_eq!(payload["schema"], 2);
    assert_eq!(payload["week"], "2026-W49");
    assert_eq!(payload["agent"], "claude-code");
    assert_eq!(payload["beaver_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        payload["os"],
        payload::known(
            std::env::consts::OS,
            &["linux", "macos", "windows", "freebsd"]
        )
    );
    assert_eq!(
        payload["arch"],
        payload::known(
            std::env::consts::ARCH,
            &["x86_64", "x86", "aarch64", "arm", "riscv64"]
        )
    );
    assert_eq!(payload["totals"]["requests"], 10);
    assert_eq!(payload["totals"]["tool_failures"], 3);
    assert_eq!(payload["totals"]["failure_loops"], 1);
    assert_eq!(payload["tokens"]["input"], "1M-2M");
    assert_eq!(payload["tokens"]["cache_read"], "2M-4M");
    assert_eq!(payload["tokens"]["cache_write"], "128-256");
    assert_eq!(payload["tokens"]["output"], "0");
    assert_eq!(payload["cache_hit_share"], "40-50%");
    assert_eq!(payload["subagent_request_share"], "50-60%");
    assert_eq!(payload["startup_prompt_p50"], "16K-32K");
    assert_eq!(
        payload["mcp_servers"],
        json!({"configured": 3, "unused": 2})
    );
    assert_eq!(payload["plugins_enabled"], 2);
    assert_eq!(
        payload["delegation"],
        json!({"calls": 5, "passed": 3, "failed": 1})
    );
    assert!(!payload.to_string().contains("cost"));
}

#[test]
fn a_model_is_a_table_row_or_other() {
    let payload = payload_of(&summary());
    assert_eq!(
        payload["models"],
        json!([
            {"model": "other", "requests": "4-8"},
            {"model": "sonnet", "requests": "4-8"},
        ])
    );
    // The row of the model is a row of the default table.
    let table = Prices::default();
    let name = payload["models"][1]["model"].as_str().unwrap();
    assert!(table.names().any(|row| row == name));
}

#[test]
fn a_tool_is_on_the_list_or_other() {
    let payload = payload_of(&summary());
    assert_eq!(
        payload["tools"],
        json!([
            {"tool": "Bash", "calls": 7, "failures": 2},
            {"tool": "other", "calls": 5, "failures": 1},
        ])
    );
    let text = payload.to_string();
    for name in ["acme", "mcp__", "MyCustomTool", "secret", "private"] {
        assert!(!text.contains(name), "{name}");
    }
}

#[test]
fn an_empty_summary_gives_a_valid_payload() {
    let payload = payload_of(&json!({"totals": {"requests": 0, "sessions": 0}}));
    assert_eq!(payload["tools"], json!([]));
    assert_eq!(payload["models"], json!([]));
    assert_eq!(payload["startup_prompt_p50"], Value::Null);
    assert_eq!(payload["subagent_request_share"], "0-10%");
    assert_eq!(payload["tokens"]["input"], "0");
}

#[test]
fn the_ranges_follow_powers_of_two() {
    let cases = [
        (0, "0"),
        (1, "1-2"),
        (2, "2-4"),
        (3, "2-4"),
        (4, "4-8"),
        (1023, "512-1K"),
        (1024, "1K-2K"),
        ((1 << 20) - 1, "512K-1M"),
        (1 << 20, "1M-2M"),
        ((1 << 21) - 1, "1M-2M"),
        (1 << 30, "1G-2G"),
        (u64::MAX, "8388608T-16777216T"),
    ];
    for (n, want) in cases {
        assert_eq!(range(n), want, "{n}");
    }
}

#[test]
fn the_shares_follow_steps_of_ten_percent() {
    let cases = [
        (0.0, "0-10%"),
        (0.0999, "0-10%"),
        (0.1, "10-20%"),
        (0.3, "30-40%"),
        (0.7, "70-80%"),
        (0.999, "90-100%"),
        (1.0, "100%"),
        (1.5, "100%"),
        (-1.0, "0-10%"),
        (f64::NAN, "0-10%"),
    ];
    for (value, want) in cases {
        assert_eq!(share(value), want, "{value}");
    }
}

#[test]
fn the_week_is_the_iso_week_of_utc() {
    assert_eq!(iso_week(1_767_225_600), "2026-W01");
    assert_eq!(iso_week(1_766_966_400), "2026-W01");
    assert_eq!(iso_week(1_766_880_000 + 86_399), "2025-W52");
    assert_eq!(iso_week(1_609_632_000), "2020-W53");
    assert_eq!(iso_week(NOW), "2026-W49");
    assert_eq!(iso_week(i64::MAX), "unknown");
}

fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

fn answered(answer: Answer, version: u32) -> Settings {
    let mut settings = Settings::default();
    settings.telemetry.answer = answer;
    settings.telemetry.question_version = version;
    settings
}

/// Settings, variables, the result of the switch, and the reason.
type Case<'a> = (Settings, &'a [(&'a str, &'a str)], bool, Reason);

#[test]
fn the_switch_follows_the_answer_the_version_and_the_variables() {
    let yes = answered(Answer::Yes, QUESTION_VERSION);
    let old = QUESTION_VERSION - 1;
    let cases: [Case; 14] = [
        (yes.clone(), &[], true, Reason::SettingOn),
        (
            yes.clone(),
            &[("BEAVER_TELEMETRY", "0")],
            false,
            Reason::BeaverVariable,
        ),
        (
            yes.clone(),
            &[("BEAVER_TELEMETRY", "1")],
            true,
            Reason::SettingOn,
        ),
        (
            yes.clone(),
            &[("DO_NOT_TRACK", "1")],
            false,
            Reason::DoNotTrack,
        ),
        (
            yes.clone(),
            &[("DO_NOT_TRACK", "0")],
            true,
            Reason::SettingOn,
        ),
        (
            yes.clone(),
            &[("DO_NOT_TRACK", "")],
            true,
            Reason::SettingOn,
        ),
        (yes.clone(), &[("CI", "true")], false, Reason::Ci),
        (yes.clone(), &[("CI", "")], true, Reason::SettingOn),
        (
            answered(Answer::No, QUESTION_VERSION),
            &[],
            false,
            Reason::SettingOff,
        ),
        (Settings::default(), &[], false, Reason::NotAsked),
        (answered(Answer::Unset, 0), &[], false, Reason::NotAsked),
        (answered(Answer::Yes, old), &[], false, Reason::OldQuestion),
        (answered(Answer::No, old), &[], false, Reason::OldQuestion),
        (
            answered(Answer::Yes, QUESTION_VERSION + 1),
            &[],
            false,
            Reason::OldQuestion,
        ),
    ];
    for (settings, pairs, want, why) in cases {
        let env = env_of(pairs);
        assert_eq!(effective_enabled(&settings, &env), want, "{pairs:?}");
        assert_eq!(reason(&settings, &env), why, "{pairs:?}");
    }
}

#[test]
fn the_question_is_due_for_unset_and_for_an_old_version() {
    assert!(Settings::default().telemetry.needs_question());
    assert!(
        answered(Answer::No, QUESTION_VERSION - 1)
            .telemetry
            .needs_question()
    );
    assert!(
        !answered(Answer::No, QUESTION_VERSION)
            .telemetry
            .needs_question()
    );
    assert!(
        !answered(Answer::Yes, QUESTION_VERSION)
            .telemetry
            .needs_question()
    );
}

#[test]
fn server_is_set_without_query_or_fragment() {
    let endpoint = ENDPOINT.expect("endpoint is set");
    assert!(endpoint.starts_with("https://"));
    assert!(!endpoint.contains('?') && !endpoint.contains('#'));
    assert_eq!(
        send_note(),
        "The next report goes to beaver-report.tessovix.com, only after you answer yes."
    );
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-telemetry-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn a_real_summary_leaks_no_name_nor_path() {
    let tmp = TempDir::new();
    let logs = tmp.0.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let time = jiff::Timestamp::now().to_string();
    let lines = [
        json!({"type": "assistant", "sessionId": "SESSION-FAKE-77", "requestId": "r1",
            "timestamp": time, "cwd": "/home/fakeuser/FAKE-PROJECT",
            "message": {"id": "m1", "model": "fake-llm-zeta",
                "usage": {"input_tokens": 1000, "output_tokens": 10},
                "content": [{"type": "tool_use", "id": "t1", "name": "mcp__fakeserver__go", "input": {}},
                    {"type": "tool_use", "id": "t2", "name": "Bash", "input": {}}]}}),
        json!({"type": "user", "sessionId": "SESSION-FAKE-77", "timestamp": time,
            "cwd": "/home/fakeuser/FAKE-PROJECT",
            "message": {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "t2", "is_error": true, "content": "x"}]}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(logs.join("s.jsonl"), text).unwrap();
    let home = tmp.0.join("home");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::write(
        home.join(".claude.json"),
        r#"{"mcpServers": {"fakeserver": {"command": "FAKE-CMD"}, "idle-fake-server": {}}}"#,
    )
    .unwrap();
    std::fs::write(
        home.join(".claude/settings.json"),
        r#"{"enabledPlugins": {"fakeplugin@fake-market": true, "off@m": false}}"#,
    )
    .unwrap();
    let source = Source::new(vec![logs], Prices::default()).with_mcp_home(home.clone());
    let payload = collect(&Inputs {
        source: &source,
        home: Some(&home),
        data: Some(&tmp.0),
        unix_seconds: NOW,
        effort_mode: crate::saver::EffortMode::Shadow,
    });
    let value = serde_json::to_value(&payload).unwrap();
    let text = value.to_string();
    for secret in [
        "SESSION", "FAKE", "fake", "fakeuser", "home", "idle", "zeta", "mcp__",
    ] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    assert_eq!(value["totals"]["requests"], 1);
    assert_eq!(value["totals"]["tool_failures"], 1);
    assert_eq!(
        value["models"],
        json!([{"model": "other", "requests": "1-2"}])
    );
    assert_eq!(value["mcp_servers"], json!({"configured": 2, "unused": 1}));
    assert_eq!(value["plugins_enabled"], 1);
    assert_eq!(
        value["tools"],
        json!([{"tool": "Bash", "calls": 1, "failures": 1},
            {"tool": "other", "calls": 1, "failures": 0}])
    );
}

#[test]
fn no_log_directory_gives_an_empty_payload() {
    let source = Source::new(
        vec![PathBuf::from("/nonexistent-beaver-test")],
        Prices::default(),
    );
    let payload = collect(&Inputs {
        source: &source,
        home: None,
        data: None,
        unix_seconds: NOW,
        effort_mode: crate::saver::EffortMode::Shadow,
    });
    let value = serde_json::to_value(&payload).unwrap();
    assert_eq!(value["totals"]["requests"], 0);
    assert_eq!(value["mcp_servers"], json!({"configured": 0, "unused": 0}));
}

#[test]
fn the_module_uses_no_network_client() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![dir.join("telemetry.rs")];
    for entry in std::fs::read_dir(dir.join("telemetry")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            files.push(path);
        }
    }
    // The names are built from parts, so that this file does not match itself.
    let banned = [
        ["req", "west"].concat(),
        ["hy", "per"].concat(),
        ["Tcp", "Stream"].concat(),
    ];
    for file in files.iter().filter(|f| !f.ends_with("tests.rs")) {
        let text = std::fs::read_to_string(file).unwrap();
        for name in &banned {
            assert!(
                !text.contains(name.as_str()),
                "{} in {}",
                name,
                file.display()
            );
        }
    }
}

#[test]
fn a_system_or_processor_that_the_report_does_not_name_is_other() {
    assert_eq!(payload::known("linux", &["linux", "macos"]), "linux");
    assert_eq!(payload::known("openbsd", &["linux", "macos"]), "other");
    assert_eq!(payload::known("s390x", &["x86_64", "aarch64"]), "other");
    assert_eq!(payload::known("", &["linux"]), "other");
}
