#![allow(clippy::unwrap_used, reason = "test code")]
//! The effort saver in the hook, with made-up files in a temporary directory.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::shadow::repo_of;
use super::tail::last_effort_in;
use super::*;
use crate::meter::Effort;
use crate::meter::time::format_utc;
use crate::paths::load_or_create_salt;
use crate::profile::salted_hash;
use crate::saver::{
    EffortStats, LevelStats, NoAdvice, RepoStats, read_shadow, save_stats, shadow_path, stats_path,
};
use crate::settings::settings_path;

pub(super) const SESSION: &str = "SESSION-MARKER-c4d1";
const REPLY_SECS: u64 = 1_800_000_000;
pub(super) const NOW_MS: u64 = (REPLY_SECS + 60) * 1000;

/// A main request line at `secs` with `tokens` cache reads and the `effort` field.
fn reply(secs: u64, tokens: u64, effort: Value) -> String {
    let mut line = json!({"type": "assistant", "sessionId": SESSION,
        "timestamp": format_utc(secs),
        "message": {"id": format!("m{secs}"), "model": "claude-sonnet-4",
            "usage": {"input_tokens": 5, "cache_read_input_tokens": tokens, "output_tokens": 1}}});
    if !effort.is_null() {
        line["effort"] = effort;
    }
    line.to_string()
}

#[test]
fn the_last_effort_of_the_tail_wins() {
    let text = [
        reply(1, 10, json!("medium")),
        reply(2, 10, json!("high")),
        reply(3, 10, Value::Null),
    ]
    .join("\n");
    assert_eq!(last_effort_in(text.as_bytes(), false), Some(Effort::High));
    let none = [reply(1, 10, Value::Null), reply(2, 10, json!("turbo"))].join("\n");
    assert_eq!(last_effort_in(none.as_bytes(), false), None);
}

fn no_refresh() {}

fn no_env(_: &str) -> Option<String> {
    None
}

pub(super) struct Fixture {
    pub(super) base: PathBuf,
    root: PathBuf,
    pub(super) data: PathBuf,
    transcript: PathBuf,
}

impl Fixture {
    pub(super) fn new(tokens: u64, effort: Value) -> Self {
        let base = std::env::temp_dir().join(format!("beaver-shadow-{}", uuid::Uuid::new_v4()));
        let root = base.join("projects");
        std::fs::create_dir_all(root.join("p")).unwrap();
        let transcript = root.join("p/t.jsonl");
        std::fs::write(&transcript, reply(REPLY_SECS, tokens, effort) + "\n").unwrap();
        Self {
            data: base.join("data"),
            base,
            root,
            transcript,
        }
    }

    pub(super) fn host(&self) -> Host<'static> {
        Host {
            roots: vec![self.root.clone()],
            settings_file: None,
            data_dir: Some(self.data.clone()),
            now_ms: NOW_MS,
            env: &no_env,
            refresh: &no_refresh,
        }
    }

    pub(super) fn stdin(&self, cwd: &str) -> String {
        json!({"session_id": SESSION, "transcript_path": self.transcript, "cwd": cwd,
            "prompt": "PROMPT"})
        .to_string()
    }

    pub(super) fn shadow(&self) -> Vec<crate::saver::ShadowEvent> {
        read_shadow(&shadow_path(&self.data))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

pub(super) fn level(effort: Effort, passed: u64, cost: f64) -> LevelStats {
    LevelStats {
        effort,
        passed,
        median_cost_usd: Some(cost),
        rework_share: 0.1,
    }
}

/// Numbers that advise medium for high.
pub(super) fn advising() -> Vec<LevelStats> {
    vec![level(Effort::Medium, 30, 1.0), level(Effort::High, 10, 3.0)]
}

#[test]
fn the_shadow_event_has_the_advice_and_the_output_does_not_change() {
    let fx = Fixture::new(180_000, json!("high"));
    let host = fx.host();
    let stats = EffortStats {
        written_ms: NOW_MS,
        all: advising(),
        repos: Vec::new(),
    };
    save_stats(&stats_path(&fx.data), &stats).unwrap();
    let out = run(fx.stdin("/w/a").as_bytes(), &host).unwrap();
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 1);
    assert!(!out.contains("medium") && !out.contains("effort"));
    let events = fx.shadow();
    assert_eq!(events.len(), 1);
    let salt = load_or_create_salt(&fx.data).unwrap();
    assert_eq!(events[0].session, salted_hash(&salt, SESSION));
    assert_eq!(events[0].current, Some(Effort::High));
    assert_eq!(events[0].advised, Some(Effort::Medium));
    assert_eq!(events[0].ts_ms, NOW_MS);
    let text = std::fs::read_to_string(shadow_path(&fx.data)).unwrap();
    for secret in [SESSION, "PROMPT", "/w/a"] {
        assert!(!text.contains(secret), "{secret}");
    }
}

#[test]
fn a_small_context_gives_no_output_and_one_shadow_event() {
    let fx = Fixture::new(1_000, Value::Null);
    assert_eq!(run(fx.stdin("/w").as_bytes(), &fx.host()), None);
    let events = fx.shadow();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].reason, Some(NoAdvice::NoEffort));
}

#[test]
fn the_switch_off_writes_no_shadow_event() {
    let fx = Fixture::new(1_000, json!("high"));
    let file = settings_path(&fx.base.join("config"));
    let mut settings = crate::settings::Settings::default();
    settings.saver.effort = crate::saver::EffortMode::Off;
    settings.save(&file).unwrap();
    let mut host = fx.host();
    host.settings_file = Some(file);
    assert_eq!(run(fx.stdin("/w").as_bytes(), &host), None);
    assert!(fx.shadow().is_empty());
}

#[test]
fn the_shadow_runs_with_the_notice_off() {
    let fx = Fixture::new(180_000, json!("high"));
    let file = settings_path(&fx.base.join("config"));
    let mut settings = crate::settings::Settings::default();
    settings.nudge.enabled = false;
    settings.save(&file).unwrap();
    let mut host = fx.host();
    host.settings_file = Some(file);
    assert_eq!(run(fx.stdin("/w").as_bytes(), &host), None);
    assert_eq!(fx.shadow()[0].reason, Some(NoAdvice::NoStats));
}

#[test]
fn the_repository_of_the_working_directory_is_its_nearest_parent_in_the_numbers() {
    let salt = "salt";
    let stats = EffortStats {
        written_ms: NOW_MS,
        all: advising(),
        repos: vec![RepoStats {
            repo: salted_hash(salt, "/work/alpha"),
            levels: Vec::new(),
        }],
    };
    let sub = std::path::Path::new("/work/alpha/src/deep");
    assert_eq!(
        repo_of(&stats, salt, sub),
        Some(salted_hash(salt, "/work/alpha"))
    );
    assert_eq!(
        repo_of(&stats, salt, std::path::Path::new("/work/beta")),
        None
    );
}
