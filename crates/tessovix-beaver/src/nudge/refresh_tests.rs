#![allow(clippy::unwrap_used, reason = "test code")]
//! The refresh of the effort numbers: the decision, and the call in the hook.

use std::cell::Cell;
use std::path::PathBuf;

use super::refresh::{REFRESH_PAUSE_MS, STATS_REFRESH_AGE_MS, needs_refresh};
use super::*;
use crate::saver::{EffortMode, EffortStats, save_stats, stats_path};
use crate::settings::{Settings, settings_path};

const NOW_MS: u64 = 1_800_000_000_000;

#[test]
fn the_numbers_are_old_at_exactly_24_hours() {
    assert!(!needs_refresh(
        Some(NOW_MS - STATS_REFRESH_AGE_MS + 1),
        None,
        NOW_MS
    ));
    assert!(needs_refresh(
        Some(NOW_MS - STATS_REFRESH_AGE_MS),
        None,
        NOW_MS
    ));
    assert!(needs_refresh(None, None, NOW_MS));
}

#[test]
fn the_pause_ends_at_exactly_1_hour() {
    assert!(!needs_refresh(
        None,
        Some(NOW_MS - REFRESH_PAUSE_MS + 1),
        NOW_MS
    ));
    assert!(needs_refresh(None, Some(NOW_MS - REFRESH_PAUSE_MS), NOW_MS));
}

#[test]
fn a_marker_in_the_future_does_not_block_the_refresh() {
    assert!(needs_refresh(None, Some(NOW_MS + 1), NOW_MS));
}

fn no_env(_: &str) -> Option<String> {
    None
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-refresh-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        Self(dir)
    }

    fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    /// Runs the hook with no input and returns the number of refresh starts.
    fn run_hook(&self, now_ms: u64, settings_file: Option<PathBuf>) -> u32 {
        let count = Cell::new(0);
        let start = || count.set(count.get() + 1);
        let host = Host {
            roots: Vec::new(),
            settings_file,
            data_dir: Some(self.data()),
            now_ms,
            env: &no_env,
            refresh: &start,
        };
        assert_eq!(run(std::io::empty(), &host), None);
        count.get()
    }

    fn save_stats_at(&self, written_ms: u64) {
        let stats = EffortStats {
            written_ms,
            all: Vec::new(),
            repos: Vec::new(),
        };
        save_stats(&stats_path(&self.data()), &stats).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn the_hook_starts_one_refresh_for_old_numbers_and_then_waits() {
    let dir = Dir::new();
    dir.save_stats_at(NOW_MS - STATS_REFRESH_AGE_MS);
    assert_eq!(dir.run_hook(NOW_MS, None), 1);
    assert_eq!(dir.run_hook(NOW_MS + 60_000, None), 0);
    assert_eq!(dir.run_hook(NOW_MS + REFRESH_PAUSE_MS, None), 1);
}

#[test]
fn the_hook_starts_a_refresh_when_the_numbers_are_missing() {
    assert_eq!(Dir::new().run_hook(NOW_MS, None), 1);
}

#[test]
fn the_hook_starts_no_refresh_for_new_numbers() {
    let dir = Dir::new();
    dir.save_stats_at(NOW_MS - 1000);
    assert_eq!(dir.run_hook(NOW_MS, None), 0);
}

#[test]
fn the_hook_starts_no_refresh_when_the_saver_is_off() {
    let dir = Dir::new();
    let file = settings_path(&dir.0.join("config"));
    let mut settings = Settings::default();
    settings.saver.effort = EffortMode::Off;
    settings.save(&file).unwrap();
    assert_eq!(dir.run_hook(NOW_MS, Some(file)), 0);
}
