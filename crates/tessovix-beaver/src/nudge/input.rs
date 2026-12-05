//! The input of the hook: the JSON on standard input, and the check of the transcript path.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The most bytes of standard input that the hook reads.
const MAX_INPUT_BYTES: u64 = 1024 * 1024;
const MAX_SESSION_CHARS: usize = 128;
/// A longer working directory does not count.
const MAX_CWD_BYTES: usize = 4096;

/// The fields that the hook needs. The field `prompt` has no field here, so serde skips it
/// and the hook never holds it as a string.
#[derive(Deserialize)]
struct Raw {
    session_id: Option<String>,
    transcript_path: Option<String>,
    cwd: Option<String>,
}

/// The fields of the input that the hook uses.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct HookInput {
    pub(super) session_id: String,
    pub(super) transcript_path: PathBuf,
    /// The working directory of the session. `None`: missing or not valid.
    pub(super) cwd: Option<PathBuf>,
}

/// Reads at most 1 MiB. `None` if the JSON or a field is not valid.
pub(super) fn read_input(reader: impl Read) -> Option<HookInput> {
    let mut bytes = Vec::new();
    reader.take(MAX_INPUT_BYTES).read_to_end(&mut bytes).ok()?;
    let raw: Raw = serde_json::from_slice(&bytes).ok()?;
    let session_id = raw.session_id?;
    let is_clean = !session_id.is_empty()
        && session_id.chars().count() <= MAX_SESSION_CHARS
        && !session_id.chars().any(char::is_control);
    let path = PathBuf::from(raw.transcript_path?);
    let cwd = raw
        .cwd
        .filter(|cwd| cwd.len() <= MAX_CWD_BYTES && !cwd.chars().any(char::is_control))
        .map(PathBuf::from)
        .filter(|cwd| cwd.is_absolute());
    (is_clean && path.is_absolute()).then_some(HookInput {
        session_id,
        transcript_path: path,
        cwd,
    })
}

/// The real path of `path` if it is a regular file inside one of `roots`. A link that leads out
/// of the roots, or a missing file, gives `None`.
pub(super) fn checked_transcript(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let real = path.canonicalize().ok()?;
    if !real.is_file() {
        return None;
    }
    let is_inside = roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| real.starts_with(root));
    is_inside.then_some(real)
}
