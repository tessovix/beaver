//! The two files of the hook in the data directory: the state of each session, and the events.
//!
//! The files hold salted hashes of session ids, token counts, and times. They hold no session id,
//! no path, and no text of a prompt. Each write goes through a temporary file and a rename.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::decide::{Kind, SessionState};
use crate::settings::replace_file;

const STATE_FILE: &str = "nudge-state.json";
const EVENTS_FILE: &str = "nudges.jsonl";
/// The most sessions in the state file. The oldest entries go first.
pub(super) const MAX_STATE_ENTRIES: usize = 200;
/// The most lines in the events file. The oldest lines go first.
pub(super) const MAX_EVENT_LINES: usize = 5000;
/// A file that is larger than this is not a file of the hook.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// The state of each session, by the salted hash of its id.
pub(super) type States = BTreeMap<String, SessionState>;

/// One notice that the hook showed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// The time of the notice, in Unix milliseconds.
    pub ts_ms: u64,
    /// The kind of the notice.
    pub kind: Kind,
    /// The salted hash of the session id.
    pub session_hash: String,
    /// The prompt tokens at the notice, to the nearest 10 000.
    pub tokens_bucket: u64,
}

/// The events file in the data directory `dir`.
pub fn events_path(dir: &Path) -> PathBuf {
    dir.join(EVENTS_FILE)
}

pub(super) fn state_path(dir: &Path) -> PathBuf {
    dir.join(STATE_FILE)
}

fn read_limited(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// The state file. A file that is missing or not valid gives an empty map.
pub(super) fn load_states(path: &Path) -> States {
    read_limited(path)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Saves the states. It first removes the oldest entries above the cap.
pub(super) fn save_states(path: &Path, mut states: States) -> std::io::Result<()> {
    while states.len() > MAX_STATE_ENTRIES {
        let Some(oldest) = states
            .iter()
            .min_by_key(|(_, state)| state.updated_ms)
            .map(|(key, _)| key.clone())
        else {
            break;
        };
        states.remove(&oldest);
    }
    let text = serde_json::to_vec(&states).map_err(std::io::Error::other)?;
    replace_file(path, &text)
}

/// The events of the file, the oldest first. A line that is not valid does not count.
pub fn read_events(path: &Path) -> Vec<Event> {
    let Some(bytes) = read_limited(path) else {
        return Vec::new();
    };
    bytes
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// Adds one event. The file keeps the last 5000 lines.
pub(super) fn append_event(path: &Path, event: &Event) -> std::io::Result<()> {
    let mut lines: Vec<String> = read_limited(path)
        .map(|bytes| {
            String::from_utf8_lossy(&bytes)
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    lines.push(serde_json::to_string(event).map_err(std::io::Error::other)?);
    let skip = lines.len().saturating_sub(MAX_EVENT_LINES);
    let mut text = lines[skip..].join("\n");
    text.push('\n');
    replace_file(path, text.as_bytes())
}
