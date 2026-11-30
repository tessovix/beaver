use std::path::{Path, PathBuf};

use anyhow::Result;

use super::super::{Agent, run_with};
use crate::container::Place;

const URL: &str = "http://127.0.0.1:4000";

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("beaver-key-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs setup with HOME set to `home` and `ANTHROPIC_API_KEY` set to `key`.
fn go(agent: Agent, home: &Path, remove: bool, key: Option<&str>) -> Result<String> {
    let h = home.to_string_lossy().into_owned();
    let env = move |k: &str| match k {
        "HOME" => Some(h.clone()),
        "ANTHROPIC_API_KEY" => key.map(str::to_owned),
        _ => None,
    };
    run_with(agent, URL, remove, false, &env, &Place::Native)
}

fn write_settings(home: &Path, text: &str) -> PathBuf {
    let p = home.join(".claude/settings.json");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
    p
}

#[test]
fn no_key_source_is_an_error_and_writes_nothing() {
    for key in [None, Some("")] {
        let home = tmp();
        let err = go(Agent::ClaudeCode, &home, false, key).unwrap_err();
        let err = err.to_string();
        assert!(err.contains("subscription sign-in"), "{err}");
        assert!(err.contains("ANTHROPIC_API_KEY") && err.contains("apiKeyHelper"));
        assert!(!home.join(".claude").exists());
    }
}

#[test]
fn settings_without_a_usable_key_source_stay_unchanged() {
    for text in [
        r#"{"model":"x"}"#,
        r#"{"env":{"ANTHROPIC_API_KEY":""}}"#,
        r#"{"apiKeyHelper":""}"#,
        r#"{"env":{"apiKeyHelper":"/bin/key"}}"#,
        r#"{"ANTHROPIC_API_KEY":"sk-ant-api03-x"}"#,
        r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:4000"}}"#,
    ] {
        let home = tmp();
        let p = write_settings(&home, text);
        assert!(go(Agent::ClaudeCode, &home, false, None).is_err(), "{text}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
    }
}

#[test]
fn each_key_source_permits_setup() {
    for (settings, key) in [
        (None, Some("sk-ant-api03-x")),
        (
            Some(r#"{"env":{"ANTHROPIC_API_KEY":"sk-ant-api03-x"}}"#),
            None,
        ),
        (Some(r#"{"apiKeyHelper":"/bin/key"}"#), None),
    ] {
        let home = tmp();
        let p = home.join(".claude/settings.json");
        if let Some(text) = settings {
            write_settings(&home, text);
        }
        let msg = go(Agent::ClaudeCode, &home, false, key).unwrap();
        assert!(!msg.contains("sk-ant-"), "{msg}");
        assert!(std::fs::read_to_string(&p).unwrap().contains(URL));
    }
}

#[test]
fn remove_works_without_a_key() {
    let home = tmp();
    let p = write_settings(
        &home,
        r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:4000"}}"#,
    );
    go(Agent::ClaudeCode, &home, true, None).unwrap();
    assert!(!std::fs::read_to_string(&p).unwrap().contains(URL));
    let msg = go(Agent::ClaudeCode, &home, true, None).unwrap();
    assert!(msg.contains("Nothing to remove"));
}

#[test]
fn other_agents_need_no_key() {
    for agent in [Agent::Codex, Agent::Opencode] {
        go(agent, &tmp(), false, None).unwrap();
    }
}
