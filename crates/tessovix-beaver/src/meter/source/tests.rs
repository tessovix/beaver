//! The save of the hours of all agents, and the hours of a report. All data here is invented.

use serde_json::{Value, json};

use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-source-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A directory with a Claude Code log: two requests in one hour and one in a later hour.
fn logs(tmp: &TempDir) -> PathBuf {
    let line = |id: &str, time: &str| {
        json!({"type": "assistant", "sessionId": "SESSION-5d1e", "requestId": id,
            "timestamp": time, "cwd": "/w/SECRET-MARKER",
            "message": {"id": id, "model": "claude-sonnet-4",
                "usage": {"input_tokens": 1000, "output_tokens": 10}}})
        .to_string()
    };
    let dir = tmp.0.join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    let lines = [
        line("a", "2026-11-20T10:00:00Z"),
        line("b", "2026-11-20T10:59:59.999Z"),
        line("c", "2026-11-20T12:30:00Z"),
    ];
    std::fs::write(dir.join("s.jsonl"), lines.join("\n")).unwrap();
    dir
}

fn report_of(source: &Source, project: Option<&str>) -> Value {
    let summary = source.report(100_000, project.map(str::to_owned)).unwrap();
    serde_json::to_value(summary).unwrap()
}

#[test]
fn the_hours_add_up_to_the_requests() {
    let tmp = TempDir::new();
    let report = report_of(&Source::new(vec![logs(&tmp)], Prices::default()), None);
    let hours = report["hours"].as_array().unwrap();
    let got: Vec<(u64, u64, u64)> = hours
        .iter()
        .map(|h| {
            let number = |name: &str| h[name].as_u64().unwrap();
            (number("start"), number("requests"), number("tokens"))
        })
        .collect();
    assert_eq!(got, [(1_795_168_800, 2, 2020), (1_795_176_000, 1, 1010)]);
    assert_eq!(report["totals"]["requests"], 3);
    let cost: f64 = hours.iter().map(|h| h["cost_usd"].as_f64().unwrap()).sum();
    assert!((cost - report["totals"]["cost_usd"].as_f64().unwrap()).abs() < 1e-12);
    assert!(report.get("saved_only_requests").is_none());
    assert!(report.get("history_note").is_none());
}

#[test]
fn a_project_filter_does_not_read_or_write_the_saved_hours() {
    let tmp = TempDir::new();
    let file = tmp.0.join("hours.json");
    // A file that Beaver cannot use shows a read: the report gets a note.
    std::fs::write(&file, "not json").unwrap();
    let source = Source::new(vec![logs(&tmp)], Prices::default()).with_history(file.clone());
    let report = report_of(&source, Some("SECRET"));
    assert!(report.get("history_note").is_none());
    assert_eq!(report["hours"].as_array().unwrap().len(), 2);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    assert!(report_of(&source, None)["history_note"].is_string());
    std::fs::remove_file(&file).unwrap();
    report_of(&source, Some("SECRET"));
    assert!(!file.exists());
}

#[test]
fn the_save_reads_each_agent_with_a_location() {
    let tmp = TempDir::new();
    let dir = logs(&tmp);
    let data = tmp.0.join("data");
    save_history_of(&data, |format| match format {
        LogFormat::ClaudeCode => vec![dir.clone()],
        LogFormat::Codex => vec![tmp.0.join("none")],
        // A location that is not a database gives a warning, and the save continues.
        LogFormat::OpenCode => vec![dir.clone()],
        _ => Vec::new(),
    });
    let text = std::fs::read_to_string(data.join("hours.json")).unwrap();
    let saved: Value = serde_json::from_str(&text).unwrap();
    let agents: Vec<&String> = saved["agents"].as_object().unwrap().keys().collect();
    assert_eq!(agents, ["claude-code"]);
    assert_eq!(
        saved["agents"]["claude-code"]["1795168800"][0]["requests"],
        2
    );
    // The file holds no session id, no directory and no path.
    for secret in ["SESSION", "SECRET", "/w", "logs"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
}

#[test]
fn the_saved_name_of_an_agent_is_its_command_line_name() {
    for format in LogFormat::value_variants() {
        let value = format.to_possible_value().unwrap();
        assert_eq!(format.name(), value.get_name());
    }
}

#[test]
fn a_source_of_the_default_locations_keeps_the_agent_and_the_extras() {
    let tmp = TempDir::new();
    let data = tmp.0.join("data");
    let home = tmp.0.join("home");
    for &format in LogFormat::value_variants() {
        let dirs = vec![tmp.0.join(format.name())];
        let source = Source::of_default_locations(
            format,
            dirs.clone(),
            Some(data.clone()),
            Some(home.clone()),
        );
        assert_eq!(source.format, format);
        assert_eq!(source.dirs, dirs);
        assert_eq!(source.history, Some(history::history_path(&data)));
        assert_eq!(source.nudge_dir, Some(data.clone()));
        assert_eq!(source.mcp_home, Some(home.clone()));
    }
    let bare = Source::of_default_locations(LogFormat::Codex, Vec::new(), None, None);
    assert_eq!(
        (bare.history, bare.nudge_dir, bare.mcp_home),
        (None, None, None)
    );
}
