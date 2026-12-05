//! The last main reply of a transcript. The reader takes only the end of the file.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::meter::{MainRequest, main_request};

/// The most bytes that the reader takes from the end of the transcript.
pub(super) const TAIL_BYTES: u64 = 512 * 1024;

/// The last main request with usage in the last 512 KiB of the file.
pub(super) fn last_request(path: &Path) -> Option<MainRequest> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let start = length.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    last_in(&bytes, start > 0)
}

/// The last main request in `bytes`. With `is_cut`, the first line can be partial: it does not
/// count. A line that is not valid is skipped.
pub(super) fn last_in(bytes: &[u8], is_cut: bool) -> Option<MainRequest> {
    let mut lines = bytes.split(|b| *b == b'\n');
    if is_cut {
        lines.next();
    }
    lines.rev().find_map(main_request)
}
