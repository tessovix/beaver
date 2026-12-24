//! The effort saver in shadow mode: the hook computes the advice and keeps a record of it. It
//! shows nothing to the user.

use std::path::Path;

use super::input::HookInput;
use super::tail::Tail;
use crate::profile::salted_hash;
use crate::saver::{
    Arm, EffortMode, EffortStats, ShadowEvent, advice_line, advise, append_shadow, arm_of,
    load_stats, shadow_path, stats_path,
};

/// The most parent directories of the working directory that the hook compares with the
/// repository roots of the numbers.
const MAX_DEPTH: usize = 64;

/// The event of this run and the line for the user.
pub(super) struct Assessment {
    /// The event to keep.
    pub(super) event: ShadowEvent,
    /// The advice line. Only the show arm of the A/B test, once for each session.
    pub(super) line: Option<String>,
}

/// The session of the hook run.
pub(super) struct Session<'a> {
    /// The salt of the data directory.
    pub(super) salt: &'a str,
    /// The salted hash of the session id.
    pub(super) hash: &'a str,
    /// True if the session has seen the advice line.
    pub(super) already_shown: bool,
}

/// Computes the advice. In the `Ab` mode a session of the show arm gets the advice line, if it has
/// not seen the line yet (`Session::already_shown`). The caller keeps the event with [`keep`].
pub(super) fn assess(
    data_dir: &Path,
    session: &Session,
    input: &HookInput,
    tail: &Tail,
    now_ms: u64,
    mode: EffortMode,
) -> Assessment {
    let current = tail.last_effort();
    let stats = load_stats(&stats_path(data_dir));
    let repo = stats
        .as_ref()
        .and_then(|stats| repo_of(stats, session.salt, input.cwd.as_deref()?));
    let result = advise(current, stats.as_ref(), repo.as_deref(), now_ms);
    let event = ShadowEvent::new(now_ms, session.hash.to_owned(), current, &result);
    if mode == EffortMode::On {
        let line = match (&result, session.already_shown) {
            (Ok(advice), false) => Some(advice_line(advice)),
            _ => None,
        };
        return Assessment {
            event: event.with_arm(Arm::Show, line.is_some()),
            line,
        };
    }
    if mode != EffortMode::Ab {
        return Assessment { event, line: None };
    }
    let arm = arm_of(session.hash);
    let line = match (&result, arm, session.already_shown) {
        (Ok(advice), Arm::Show, false) => Some(advice_line(advice)),
        _ => None,
    };
    Assessment {
        event: event.with_arm(arm, line.is_some()),
        line,
    }
}

/// Adds the event to the shadow file. A failure goes to the program log only.
pub(super) fn keep(data_dir: &Path, event: &ShadowEvent) {
    if append_shadow(&shadow_path(data_dir), event).is_err() {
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
