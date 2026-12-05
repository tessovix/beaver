//! The agent of the meter query, its source, and the cache key. All data here is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Mutex as StdMutex;

use serde_json::{Value, json};

use super::*;
use crate::price::Prices;
use crate::ui::harness::TempDir;

const ALL_DAYS: u32 = 3650;

fn raw(agent: Option<&str>) -> RawFilter {
    RawFilter {
        days: Some(ALL_DAYS),
        project: None,
        agent: agent.map(str::to_owned),
    }
}

/// A Claude Code log with two requests.
fn claude_logs(tmp: &TempDir) -> PathBuf {
    let line = |id: &str| {
        json!({"type": "assistant", "sessionId": "S-1", "requestId": id,
            "timestamp": "2026-11-20T10:00:00Z", "cwd": "/w/alpha",
            "message": {"id": id, "model": "claude-sonnet-4",
                "usage": {"input_tokens": 1000, "output_tokens": 10}}})
        .to_string()
    };
    let dir = tmp.0.join("claude");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("s.jsonl"), [line("a"), line("b")].join("\n")).unwrap();
    dir
}

/// A state where only Command Code has a log location: an empty directory.
fn state(tmp: &TempDir) -> State {
    let claude = Source::new(vec![claude_logs(tmp)], Prices::default());
    let empty = tmp.0.join("command-code");
    std::fs::create_dir_all(&empty).unwrap();
    let locate = move |agent: LogFormat| match agent {
        LogFormat::CommandCode => vec![empty.clone()],
        _ => Vec::new(),
    };
    State::with_locate(Arc::new(claude), Arc::new(locate), None, None)
}

async fn reply(state: &State, agent: Option<&str>) -> (StatusCode, Value) {
    let response = summary(extract::State(state.clone()), Ok(Query(raw(agent)))).await;
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[test]
fn the_agent_is_one_of_the_command_line_names() {
    let good = [
        ("claude-code", LogFormat::ClaudeCode),
        ("codex", LogFormat::Codex),
        ("opencode", LogFormat::OpenCode),
        ("deepseek-harness", LogFormat::DeepSeekHarness),
        ("command-code", LogFormat::CommandCode),
        ("copilot-cli", LogFormat::CopilotCli),
    ];
    for (name, format) in good {
        assert_eq!(Filter::try_from(raw(Some(name))).unwrap().agent, format);
    }
    assert_eq!(
        Filter::try_from(raw(None)).unwrap().agent,
        LogFormat::ClaudeCode
    );
    let long = "codex".repeat(200);
    let bad = [
        "",
        "dsh",
        "Codex",
        "CLAUDE-CODE",
        "codex ",
        " codex",
        "claude",
        "copilot",
        "none",
        &long,
    ];
    for name in bad {
        assert_eq!(Filter::try_from(raw(Some(name))), Err(BAD_AGENT), "{name}");
    }
}

#[test]
fn each_agent_gets_the_source_of_its_own_locations() {
    let tmp = TempDir::new();
    let claude = Arc::new(Source::new(Vec::new(), Prices::default()));
    let asked = Arc::new(StdMutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let dir = tmp.0.join("logs");
    let locate = move |agent: LogFormat| {
        seen.lock().unwrap().push(agent);
        match agent {
            LogFormat::Codex => Vec::new(),
            _ => vec![dir.clone()],
        }
    };
    let state = State::with_locate(Arc::clone(&claude), Arc::new(locate), None, None);
    let agents = &state.agents;
    let claude_source = agents.source(LogFormat::ClaudeCode).unwrap();
    assert!(Arc::ptr_eq(&claude_source, &claude));
    assert!(agents.source(LogFormat::Codex).is_none());
    for agent in [
        LogFormat::OpenCode,
        LogFormat::DeepSeekHarness,
        LogFormat::CommandCode,
    ] {
        let source = agents.source(agent).unwrap();
        assert!(format!("{source:?}").contains(&format!("format: {agent:?}")));
    }
    // Claude Code keeps the source of the page and does not search again.
    let expected = [
        LogFormat::Codex,
        LogFormat::OpenCode,
        LogFormat::DeepSeekHarness,
        LogFormat::CommandCode,
    ];
    assert_eq!(*asked.lock().unwrap(), expected);
}

#[tokio::test]
async fn the_cache_key_holds_the_agent() {
    let tmp = TempDir::new();
    let state = state(&tmp);
    let (status, claude) = reply(&state, Some("claude-code")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(claude["totals"]["requests"], 2);
    let (status, other) = reply(&state, Some("command-code")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other["totals"]["requests"], 0);
    let (_, default) = reply(&state, None).await;
    assert_eq!(default["totals"]["requests"], 2);
}

#[tokio::test]
async fn an_agent_with_no_logs_and_a_bad_agent_get_an_error() {
    let tmp = TempDir::new();
    let state = state(&tmp);
    let (status, body) = reply(&state, Some("codex")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["message"], NO_LOGS);
    let (status, body) = reply(&state, Some("dsh")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["message"], BAD_AGENT);
    assert_eq!(body["error"]["type"], "invalid_request_error");
}
