//! The automatic check: at most once each 24 hours, in the background.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;

use super::digest::Asset;
use super::http::HttpFetch;
use super::http::TOTAL_TIMEOUT;
use super::install::{Outcome, update};
use super::skip::{Facts, skip_reason};
use super::{BASE_VAR, NO_UPDATE_VAR, UpdateError, asset_for, local_version};
use crate::container::Place;
use crate::paths::data_dir;

/// The file in the data directory with the time of the last check.
pub(super) const STATE_FILE: &str = "update-check.json";
const CHECK_INTERVAL_SECONDS: i64 = 24 * 60 * 60;
/// The server must be up before the check starts.
const START_DELAY: Duration = Duration::from_secs(10);
const MAX_STATE_BYTES: u64 = 1024;

#[derive(Serialize, Deserialize)]
struct State {
    checked_at: i64,
}

/// True if the last check is 24 hours old or more. A time in the future (the clock went back),
/// or no time, is due.
pub(super) fn is_due(last_checked: Option<i64>, now: i64) -> bool {
    match last_checked {
        // A negative time is bad data. Saturation keeps a huge distance from overflowing.
        Some(last) if (0..=now).contains(&last) => {
            now.saturating_sub(last) >= CHECK_INTERVAL_SECONDS
        }
        _ => true,
    }
}

/// The time of the last check. A missing, large, or bad file gives `None`.
pub(super) fn read_state(path: &Path) -> Option<i64> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_STATE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return None;
    }
    let state: State = serde_json::from_slice(&bytes).ok()?;
    Some(state.checked_at)
}

pub(super) fn write_state(path: &Path, now: i64) -> std::io::Result<()> {
    let text = serde_json::to_vec(&State { checked_at: now }).map_err(std::io::Error::other)?;
    crate::settings::replace_file(path, &text)
}

fn now_seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Starts the background check. It does nothing on a system that Beaver cannot update, or where
/// the update must not run. It never stops Beaver and never blocks the proxy. Call it in a
/// Tokio runtime after the server listens. `auto_setting` is the setting `update.auto`.
pub fn spawn_auto(auto_setting: bool, place: &Place) {
    let Some(asset) = asset_for(std::env::consts::OS, std::env::consts::ARCH) else {
        return;
    };
    let container = place.is_container();
    tokio::spawn(async move {
        tokio::time::sleep(START_DELAY).await;
        let handle = Handle::current();
        let work = move || auto(auto_setting, container, asset, handle);
        match tokio::task::spawn_blocking(work).await {
            Ok(Ok(outcome)) if outcome.is_updated() => {
                eprintln!("Beaver updated. Restart it to use the new version.")
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => tracing::debug!(%error, "the automatic update did not run"),
            Err(_) => tracing::debug!("the automatic update stopped with an error"),
        }
    });
}

fn auto(
    auto_setting: bool,
    container: bool,
    asset: Asset,
    handle: Handle,
) -> Result<Outcome, UpdateError> {
    let exe = std::env::current_exe().map_err(UpdateError::ReadSelf)?;
    let no_update = std::env::var(NO_UPDATE_VAR).ok();
    let facts = Facts::probe(no_update.as_deref(), auto_setting, container, &exe);
    if let Some(reason) = skip_reason(&facts) {
        tracing::debug!(%reason, "no automatic update");
        return Ok(Outcome::UpToDate);
    }
    let Some(state) = data_dir().map(|dir| dir.join(STATE_FILE)) else {
        return Ok(Outcome::UpToDate);
    };
    check_due(&state, now_seconds(), || {
        let base = std::env::var(BASE_VAR).ok();
        let deadline = Instant::now() + TOTAL_TIMEOUT;
        let fetch = HttpFetch::new(base.as_deref(), handle, deadline)?;
        let key = super::key::key_from_env(base.as_deref())?;
        update(&exe, &fetch, asset, local_version()?, &key, deadline)
    })
}

/// Runs `run` if a check is due, and saves the time first: a failed check waits 24 hours too.
pub(super) fn check_due(
    state: &Path,
    now: i64,
    run: impl FnOnce() -> Result<Outcome, UpdateError>,
) -> Result<Outcome, UpdateError> {
    if !is_due(read_state(state), now) {
        return Ok(Outcome::UpToDate);
    }
    write_state(state, now).map_err(UpdateError::Write)?;
    run()
}
