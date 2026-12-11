#![allow(clippy::unwrap_used, reason = "test code")]
//! The hook from input to output, with made-up files in a temporary directory.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::store::{load_states, state_path};
use super::*;
use crate::meter::time::format_utc;
use crate::settings::settings_path;

const SESSION_MARKER: &str = "SESSION-MARKER-7f3a";
const PROMPT_MARKER: &str = "PROMPT-MARKER-91bc";
/// The time of the last reply of the made-up transcript, in seconds.
const REPLY_SECS: u64 = 1_800_000_000;

struct Fixture {
    base: PathBuf,
    root: PathBuf,
    data: PathBuf,
    transcript: PathBuf,
}

impl Fixture {
    /// A transcript with one reply of `tokens` prompt tokens.
    fn new(tokens: u64) -> Self {
        let base = std::env::temp_dir().join(format!("beaver-hook-{}", uuid::Uuid::new_v4()));
        let root = base.join("projects");
        let data = base.join("data");
        std::fs::create_dir_all(root.join("p")).unwrap();
        let transcript = root.join("p/t.jsonl");
        let line = json!({"type": "assistant", "sessionId": SESSION_MARKER,
            "timestamp": format_utc(REPLY_SECS),
            "message": {"id": "m", "model": "claude-sonnet-4",
                "usage": {"input_tokens": 5, "cache_read_input_tokens": tokens,
                    "output_tokens": 1}}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        Self {
            base,
            root,
            data,
            transcript,
        }
    }

    fn host<'a>(&self, now_ms: u64, env: &'a dyn Fn(&str) -> Option<String>) -> Host<'a> {
        Host {
            roots: vec![self.root.clone()],
            settings_file: None,
            data_dir: Some(self.data.clone()),
            now_ms,
            env,
            refresh: &no_refresh,
        }
    }

    fn stdin(&self, path: &Path) -> String {
        json!({"session_id": SESSION_MARKER, "transcript_path": path,
            "cwd": "/w", "hook_event_name": "UserPromptSubmit", "prompt": PROMPT_MARKER})
        .to_string()
    }

    /// All text of all files of the data directory.
    fn data_text(&self) -> String {
        let Ok(entries) = std::fs::read_dir(&self.data) else {
            return String::new();
        };
        entries
            .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

fn no_refresh() {}

fn no_env(_: &str) -> Option<String> {
    None
}

fn now_after(minutes: u64) -> u64 {
    (REPLY_SECS + minutes * 60) * 1000
}

#[test]
fn a_big_context_prints_one_object_and_writes_clean_files() {
    let fx = Fixture::new(180_000);
    let host = fx.host(now_after(1), &no_env);
    let out = run(fx.stdin(&fx.transcript).as_bytes(), &host).unwrap();
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 1);
    assert!(value["systemMessage"].as_str().unwrap().contains("180k"));
    let events = read_events(&events_path(&fx.data));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, Kind::Big);
    assert_eq!(events[0].tokens_bucket, 180_000);
    let files = fx.data_text();
    let path_text = fx.base.to_string_lossy().into_owned();
    for secret in [SESSION_MARKER, PROMPT_MARKER, path_text.as_str()] {
        assert!(!out.contains(secret), "{secret}");
        assert!(!files.contains(secret), "{secret}");
    }
    // The same prompt a minute later: the state stops the repeat.
    assert_eq!(run(fx.stdin(&fx.transcript).as_bytes(), &host), None);
    assert_eq!(read_events(&events_path(&fx.data)).len(), 1);
}

#[test]
fn a_pause_prints_the_cold_cache_notice_once() {
    let fx = Fixture::new(120_000);
    let host = fx.host(now_after(6), &no_env);
    let out = run(fx.stdin(&fx.transcript).as_bytes(), &host).unwrap();
    assert!(out.contains("you paused 6 minutes"), "{out}");
    assert_eq!(run(fx.stdin(&fx.transcript).as_bytes(), &host), None);
    assert_eq!(load_states(&state_path(&fx.data)).len(), 1);
}

#[test]
fn a_path_outside_the_roots_a_link_out_and_a_missing_file_print_nothing() {
    let fx = Fixture::new(180_000);
    let host = fx.host(now_after(1), &no_env);
    let outside = fx.base.join("outside.jsonl");
    std::fs::copy(&fx.transcript, &outside).unwrap();
    assert_eq!(run(fx.stdin(&outside).as_bytes(), &host), None);
    let missing = fx.root.join("p/none.jsonl");
    assert_eq!(run(fx.stdin(&missing).as_bytes(), &host), None);
    #[cfg(unix)]
    {
        let link = fx.root.join("p/link.jsonl");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert_eq!(run(fx.stdin(&link).as_bytes(), &host), None);
    }
    assert_eq!(run("not json".as_bytes(), &host), None);
    assert!(!fx.data.exists());
}

#[test]
fn the_variable_and_the_setting_turn_the_hook_off() {
    let fx = Fixture::new(180_000);
    let off = |name: &str| (name == "BEAVER_NUDGE").then(|| "0".to_owned());
    assert_eq!(
        run(
            fx.stdin(&fx.transcript).as_bytes(),
            &fx.host(now_after(1), &off)
        ),
        None
    );
    let file = settings_path(&fx.base.join("config"));
    let mut settings = crate::settings::Settings::default();
    settings.nudge.enabled = false;
    settings.save(&file).unwrap();
    let mut host = fx.host(now_after(1), &no_env);
    host.settings_file = Some(file);
    assert_eq!(run(fx.stdin(&fx.transcript).as_bytes(), &host), None);
    // The variable wins over the setting.
    let on = |name: &str| (name == "BEAVER_NUDGE").then(|| "1".to_owned());
    host.env = &on;
    assert!(run(fx.stdin(&fx.transcript).as_bytes(), &host).is_some());
}

#[test]
fn a_low_threshold_from_the_variable_gives_a_notice() {
    let fx = Fixture::new(30_000);
    let host = fx.host(now_after(1), &no_env);
    assert_eq!(run(fx.stdin(&fx.transcript).as_bytes(), &host), None);
    let low = |name: &str| (name == "BEAVER_NUDGE_TOKENS").then(|| "20000".to_owned());
    assert!(
        run(
            fx.stdin(&fx.transcript).as_bytes(),
            &fx.host(now_after(1), &low)
        )
        .is_some()
    );
}

#[test]
fn an_old_settings_file_without_nudge_still_loads() {
    let dir = std::env::temp_dir().join(format!("beaver-old-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = settings_path(&dir);
    std::fs::write(&file, r#"{"port": 4100, "ui_port": 4101, "local": null}"#).unwrap();
    let settings = crate::settings::Settings::load(&file).unwrap();
    assert!(settings.nudge.enabled);
    std::fs::write(&file, r#"{"port": 4100, "nudge": {"other": 1}}"#).unwrap();
    assert!(crate::settings::Settings::load(&file).is_err());
    std::fs::remove_dir_all(dir).ok();
}
