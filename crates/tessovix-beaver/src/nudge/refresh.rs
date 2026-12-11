//! The refresh of the effort numbers. The numbers file is old or missing: the hook starts one
//! background run of the breakdown, which writes the file. The hook never waits for it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::saver::{load_stats, stats_path};
use crate::settings::replace_file;

/// The age of the numbers file after which the hook starts a refresh: 24 hours.
pub const STATS_REFRESH_AGE_MS: u64 = 24 * 3_600_000;
/// The least time between two starts of a refresh: 1 hour.
pub const REFRESH_PAUSE_MS: u64 = 3_600_000;
/// The days that the background breakdown counts.
const REFRESH_DAYS: &str = "30";
const MARKER_FILE: &str = "effort-stats.refresh";

/// The marker file in the data directory `dir`. It holds the last start time in milliseconds.
fn marker_path(dir: &Path) -> PathBuf {
    dir.join(MARKER_FILE)
}

/// True when a refresh must start. The numbers are missing or older than 24 hours, and the last
/// start is missing or at least 1 hour ago. A time in the future counts as old.
pub fn needs_refresh(stats_written_ms: Option<u64>, marker_ms: Option<u64>, now_ms: u64) -> bool {
    let is_stats_old =
        stats_written_ms.is_none_or(|ms| now_ms.saturating_sub(ms) >= STATS_REFRESH_AGE_MS);
    let is_pause_over =
        marker_ms.is_none_or(|ms| ms > now_ms || now_ms.saturating_sub(ms) >= REFRESH_PAUSE_MS);
    is_stats_old && is_pause_over
}

/// Calls `start` once if a refresh is needed. It writes the marker before it calls `start`.
/// If the marker write fails, it does not start: this stops a start at each prompt.
pub fn refresh_if_needed(dir: &Path, now_ms: u64, start: &dyn Fn()) {
    // A hook that fails before its first write must leave no file: wait for the directory.
    if !dir.is_dir() {
        return;
    }
    let stats_ms = load_stats(&stats_path(dir)).map(|stats| stats.written_ms);
    let marker = marker_path(dir);
    let marker_ms = std::fs::read_to_string(&marker)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok());
    if !needs_refresh(stats_ms, marker_ms, now_ms) {
        return;
    }
    if replace_file(&marker, now_ms.to_string().as_bytes()).is_err() {
        return;
    }
    start();
}

/// Starts `beaver meter --breakdown --days 30` as a detached process with no input and no
/// output. The run writes the numbers file. A failure goes to the program log.
pub fn spawn_refresh() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut command = Command::new(exe);
    command
        .args(["meter", "--breakdown", "--days", REFRESH_DAYS])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    if command.spawn().is_err() {
        tracing::warn!("cannot start the refresh of the effort numbers");
    }
}
