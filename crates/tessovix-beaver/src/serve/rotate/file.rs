//! `key-state.json` in the data directory: the pauses that the proxy writes for the page. It
//! has key ids, times, and statuses. It has no key. Each function does blocking I/O.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::settings::replace_file;

/// More than the largest file that the proxy writes.
const MAX_BYTES: u64 = 256 * 1024;

/// The pause of one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Pause {
    /// The end of the pause (Unix milliseconds).
    pub(crate) until_ms: u64,
    /// The status that started the pause.
    pub(crate) status: u16,
}

/// Replaces the file. On Linux, only the user can read it.
pub(super) fn write(path: &Path, pauses: &BTreeMap<String, Pause>) -> io::Result<()> {
    let text = serde_json::to_vec(pauses).map_err(io::Error::other)?;
    replace_file(path, &text)
}

/// The pauses in the file, by key id. A file that is missing, too large, or not valid gives no
/// pause.
pub(crate) fn read(path: &Path) -> BTreeMap<String, Pause> {
    let mut bytes = Vec::new();
    let read = File::open(path).and_then(|f| f.take(MAX_BYTES).read_to_end(&mut bytes));
    // A file that is cut at the limit is not valid JSON.
    read.ok()
        .and_then(|_| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}
