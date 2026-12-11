//! The hook from input to output. The caller gives the files, the clock, and the variables.

use std::io::Read;
use std::path::PathBuf;

use super::config::config_of;
use super::decide::{Notice, Snapshot, decide, next_state, output, round_tokens};
use super::input::{checked_transcript, read_input};
use super::refresh::refresh_if_needed;
use super::shadow;
use super::store::{Event, append_event, events_path, load_states, save_states, state_path};
use super::tail::read_tail;
use crate::paths::load_or_create_salt;
use crate::price::Prices;
use crate::profile::salted_hash;
use crate::saver::EffortMode;
use crate::settings::Settings;

/// What the hook reads and writes. The tests give made-up values.
pub struct Host<'a> {
    /// The log directories of Claude Code. A transcript must be inside one of them.
    pub roots: Vec<PathBuf>,
    /// The settings file. `None`: the settings have their defaults.
    pub settings_file: Option<PathBuf>,
    /// The data directory. `None`: the hook shows nothing.
    pub data_dir: Option<PathBuf>,
    /// The time now, in Unix milliseconds.
    pub now_ms: u64,
    /// The environment variables.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// Starts the background refresh of the effort numbers. It must return at once.
    pub refresh: &'a dyn Fn(),
}

/// Runs the hook. The result is the JSON text for standard output, or `None` for no output.
/// Each failure gives `None`: the hook fails silent. The effort saver runs in shadow mode first:
/// it writes a record and never changes the output.
pub fn run(stdin: impl Read, host: &Host) -> Option<String> {
    let settings = match &host.settings_file {
        Some(path) => Settings::load(path).ok()?,
        None => Settings::default(),
    };
    let config = config_of(settings.nudge.enabled, host.env);
    let is_shadow = settings.saver.effort == EffortMode::Shadow;
    if !config.enabled && !is_shadow {
        return None;
    }
    if let (true, Some(dir)) = (is_shadow, host.data_dir.as_deref()) {
        refresh_if_needed(dir, host.now_ms, host.refresh);
    }
    let input = read_input(stdin)?;
    let transcript = checked_transcript(&input.transcript_path, &host.roots)?;
    let tail = read_tail(&transcript)?;
    let data_dir = host.data_dir.as_deref()?;
    let salt = load_or_create_salt(data_dir).ok()?;
    let hash = salted_hash(&salt, &input.session_id);
    if is_shadow {
        shadow::record(data_dir, &salt, &input, &tail, &hash, host.now_ms);
    }
    if !config.enabled {
        return None;
    }
    let request = tail.last_request()?;
    let price = Prices::default()
        .lookup(&request.model, None)
        .map(|p| p.at_time(request.ts_ms).for_prompt(request.prompt_tokens));
    let snapshot = Snapshot {
        ts_ms: request.ts_ms,
        prompt_tokens: request.prompt_tokens,
        price,
        cache_ttl: tail.cache_ttl(),
    };
    let state_file = state_path(data_dir);
    let mut states = load_states(&state_file);
    let old = states.get(&hash).copied().unwrap_or_default();
    let notice = decide(&snapshot, &old, &config, host.now_ms);
    let new = next_state(&snapshot, &old, notice.as_ref(), host.now_ms);
    if new != old {
        states.insert(hash.clone(), new);
        // Without a saved state the same notice would repeat at each prompt.
        save_states(&state_file, states).ok()?;
    }
    let notice = notice?;
    record(data_dir, &notice, &snapshot, hash, host.now_ms);
    Some(output(&notice))
}

/// Adds the event of the notice. The notice shows also if this write fails.
fn record(
    data_dir: &std::path::Path,
    notice: &Notice,
    snapshot: &Snapshot,
    hash: String,
    now: u64,
) {
    let event = Event {
        ts_ms: now,
        kind: notice.kind,
        session_hash: hash,
        tokens_bucket: round_tokens(snapshot.prompt_tokens),
    };
    if append_event(&events_path(data_dir), &event).is_err() {
        tracing::warn!("cannot save the event of a notice");
    }
}
