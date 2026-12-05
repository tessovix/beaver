//! The effort saver in shadow mode: the hook computes the advice and keeps a record of it. It
//! shows nothing to the user.

use std::path::Path;

use super::input::HookInput;
use super::tail::Tail;
use crate::profile::salted_hash;
use crate::saver::{
    EffortStats, ShadowEvent, advise, append_shadow, load_stats, shadow_path, stats_path,
};

/// The most parent directories of the working directory that the hook compares with the
/// repository roots of the numbers.
const MAX_DEPTH: usize = 64;

/// Computes the advice and adds a shadow event. A failure goes to the program log only.
pub(super) fn record(
    data_dir: &Path,
    salt: &str,
    input: &HookInput,
    tail: &Tail,
    session_hash: &str,
    now_ms: u64,
) {
    let current = tail.last_effort();
    let stats = load_stats(&stats_path(data_dir));
    let repo = stats
        .as_ref()
        .and_then(|stats| repo_of(stats, salt, input.cwd.as_deref()?));
    let result = advise(current, stats.as_ref(), repo.as_deref(), now_ms);
    let event = ShadowEvent::new(now_ms, session_hash.to_owned(), current, &result);
    if append_shadow(&shadow_path(data_dir), &event).is_err() {
        tracing::warn!("cannot save the shadow event of the effort saver");
    }
}

/// The salted hash of the nearest parent of `cwd` (or `cwd`) that is a repository of `stats`.
pub(super) fn repo_of(stats: &EffortStats, salt: &str, cwd: &Path) -> Option<String> {
    cwd.ancestors()
        .take(MAX_DEPTH)
        .map(|dir| salted_hash(salt, &dir.to_string_lossy()))
        .find(|hash| stats.has_repo(hash))
}
