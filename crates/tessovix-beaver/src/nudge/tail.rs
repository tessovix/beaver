//! The last main reply of a transcript. The reader takes only the end of the file.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::meter::{CacheTtl, Effort, MainRequest, main_request};

/// The most bytes that the reader takes from the end of the transcript.
pub(super) const TAIL_BYTES: u64 = 512 * 1024;

/// The end of a transcript.
pub(super) struct Tail {
    bytes: Vec<u8>,
    /// True: the first line can be partial.
    is_cut: bool,
}

impl Tail {
    /// The last main request with usage.
    pub(super) fn last_request(&self) -> Option<MainRequest> {
        last_in(&self.bytes, self.is_cut)
    }

    /// The effort level of the last main request that has one.
    pub(super) fn last_effort(&self) -> Option<Effort> {
        last_effort_in(&self.bytes, self.is_cut)
    }

    /// The cache lifetime of the last main request that wrote cache tokens.
    pub(super) fn cache_ttl(&self) -> CacheTtl {
        last_cache_ttl_in(&self.bytes, self.is_cut)
    }
}

/// The last 512 KiB of the file.
pub(super) fn read_tail(path: &Path) -> Option<Tail> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let start = length.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    Some(Tail {
        bytes,
        is_cut: start > 0,
    })
}

fn lines(bytes: &[u8], is_cut: bool) -> impl DoubleEndedIterator<Item = &[u8]> {
    let mut lines = bytes.split(|b| *b == b'\n');
    if is_cut {
        lines.next();
    }
    lines
}

/// The last main request in `bytes`. With `is_cut`, the first line can be partial: it does not
/// count. A line that is not valid is skipped.
pub(super) fn last_in(bytes: &[u8], is_cut: bool) -> Option<MainRequest> {
    lines(bytes, is_cut).rev().find_map(main_request)
}

/// The effort of the last main request in `bytes` that has a known level.
pub(super) fn last_effort_in(bytes: &[u8], is_cut: bool) -> Option<Effort> {
    lines(bytes, is_cut)
        .rev()
        .filter_map(main_request)
        .find_map(|request| request.effort)
}

/// The cache lifetime of the last main request in `bytes` that wrote cache tokens. The default
/// if none did.
pub(super) fn last_cache_ttl_in(bytes: &[u8], is_cut: bool) -> CacheTtl {
    lines(bytes, is_cut)
        .rev()
        .filter_map(main_request)
        .find_map(|request| request.cache_ttl)
        .unwrap_or_default()
}
