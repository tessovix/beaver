//! The hook from input to output. The caller gives the files, the clock, and the variables.

use std::io::Read;
use std::path::PathBuf;

use super::config::config_of;
use super::decide::{Notice, Snapshot, decide, next_state, output_lines, round_tokens};
use super::input::{checked_transcript, read_input};
use super::refresh::refresh_if_needed;
use super::shadow;
use super::store::{Event, append_event, events_path, load_states, save_states, state_path};
use super::tail::{Tail, read_tail};
use crate::paths::load_or_create_salt;
use crate::price::Prices;
use crate::profile::salted_hash;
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
/// Each failure gives `None`: the hook fails silent. The effort saver keeps a record in the modes
/// `shadow` and `ab`. Only the mode `ab` can add one advice line to the output.
pub fn run(stdin: impl Read, host: &Host) -> Option<String> {
    let settings = match &host.settings_file {
        Some(path) => Settings::load(path).ok()?,
        None => Settings::default(),
    };
    let config = config_of(settings.nudge.enabled, host.env);
    let mode = settings.saver.effort;
    if !config.enabled && !mode.records() {
        return None;
    }
    if let (true, Some(dir)) = (mode.records(), host.data_dir.as_deref()) {
        refresh_if_needed(dir, host.now_ms, host.refresh);
    }
    let input = read_input(stdin)?;
    let transcript = checked_transcript(&input.transcript_path, &host.roots)?;
    let tail = read_tail(&transcript)?;
    let data_dir = host.data_dir.as_deref()?;
    let salt = load_or_create_salt(data_dir).ok()?;
    let hash = salted_hash(&salt, &input.session_id);
    let state_file = state_path(data_dir);
    let mut states = load_states(&state_file);
    let old = states.get(&hash).copied().unwrap_or_default();
    let assessment = mode.records().then(|| {
        let session = shadow::Session {
            salt: &salt,
            hash: &hash,
            already_shown: old.effort_shown,
        };
        shadow::assess(data_dir, &session, &input, &tail, host.now_ms, mode)
    });
    let turn = config
        .enabled
        .then(|| snapshot_of(&tail))
        .flatten()
        .map(|snapshot| {
            let notice = decide(&snapshot, &old, &config, host.now_ms);
            (snapshot, notice)
        });
    let mut new = match &turn {
        Some((snapshot, notice)) => next_state(snapshot, &old, notice.as_ref(), host.now_ms),
        None => old,
    };
    let line = assessment.as_ref().and_then(|a| a.line.clone());
    if line.is_some() {
        new.effort_shown = true;
        new.updated_ms = host.now_ms;
    }
    let is_saved = new == old || {
        states.insert(hash.clone(), new);
        save_states(&state_file, states).is_ok()
    };
    if let Some(assessment) = assessment {
        let mut event = assessment.event;
        // Without a saved state the line would repeat at each prompt, so it does not show.
        event.shown &= is_saved;
        shadow::keep(data_dir, &event);
    }
    if !is_saved {
        return None;
    }
    let notice = turn.and_then(|(snapshot, notice)| Some((snapshot, notice?)));
    if let Some((snapshot, notice)) = &notice {
        record(data_dir, notice, snapshot, hash, host.now_ms);
    }
    let mut lines: Vec<&str> = notice.iter().map(|(_, n)| n.text.as_str()).collect();
    lines.extend(line.as_deref());
    (!lines.is_empty()).then(|| output_lines(&lines))
}

/// The last main reply of the transcript, with its price.
fn snapshot_of(tail: &Tail) -> Option<Snapshot> {
    let request = tail.last_request()?;
    let price = Prices::default()
        .lookup(&request.model, None)
        .map(|p| p.at_time(request.ts_ms).for_prompt(request.prompt_tokens));
    Some(Snapshot {
        ts_ms: request.ts_ms,
        prompt_tokens: request.prompt_tokens,
        price,
        cache_ttl: tail.cache_ttl(),
    })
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
