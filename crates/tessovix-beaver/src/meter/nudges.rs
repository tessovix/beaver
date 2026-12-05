//! Nudges: how many context notices the hook showed, and how many were followed by a reset.
//!
//! Definitions:
//! - The events come from the events file of the hook. Each event has the salted hash of a session
//!   id. An event matches the session of the logs whose salted hash is the same.
//! - A notice is followed if its session has a reset (see `carry`) within the next 3 main
//!   requests after the time of the notice. The first request after the notice is compared with
//!   the last request before it.
//! - A reset after a notice shows a link, not a cause. The output says so.
//! - With fewer than 10 notices, the output says that it cannot judge.
//!
//! The output holds counts and fixed text. It holds no session id and no path.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use super::carry::{is_reset, main_sessions};
use super::collect::Records;
use super::parse::Request;
use crate::nudge::{Event, Kind};
use crate::profile::salted_hash;

/// The number of main requests after a notice in which a reset counts.
const WINDOW: usize = 3;
/// Fewer notices than this are too few to judge.
const MIN_NOTICES: u64 = 10;
const NOTE: &str = "A reset after a notice shows a link, not a cause. The user may have reset \
     without the notice.";
const TOO_FEW: &str = "too few notices to judge";

/// The notices of one meter run.
#[derive(Debug, Serialize)]
pub(super) struct Nudges {
    /// All notices that the hook showed in the period.
    pub(super) shown: u64,
    /// Notices of the kind "big context".
    pub(super) big: u64,
    /// Notices of the kind "cold cache".
    pub(super) cold: u64,
    /// Notices that a reset of the same session followed.
    pub(super) followed_by_reset: u64,
    /// `followed_by_reset` over `shown`.
    pub(super) followed_rate: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) judgement: Option<&'static str>,
    pub(super) note: &'static str,
}

/// True if a reset follows `ts_ms` in `requests` (the main requests, in order).
fn is_followed(requests: &[&Request], ts_ms: u64) -> bool {
    let first = requests.partition_point(|r| r.ts_ms <= ts_ms);
    let from = first.saturating_sub(1);
    let end = (first + WINDOW).min(requests.len());
    requests[from..end]
        .windows(2)
        .any(|pair| is_reset(pair[0], pair[1]))
}

/// The nudges of `events` in `records`. `None` if there is no event. `salt` makes the hash of a
/// session id of the logs.
pub(super) fn of_records(records: &Records, events: &[Event], salt: &str) -> Option<Nudges> {
    if events.is_empty() {
        return None;
    }
    let by_hash: BTreeMap<String, Vec<&Request>> = main_sessions(records)
        .into_iter()
        .map(|(session, requests)| (salted_hash(salt, session), requests))
        .collect();
    let count = |kind: Kind| events.iter().filter(|e| e.kind == kind).count() as u64;
    let followed = events
        .iter()
        .filter(|e| {
            by_hash
                .get(&e.session_hash)
                .is_some_and(|requests| is_followed(requests, e.ts_ms))
        })
        .count() as u64;
    let shown = events.len() as u64;
    Some(Nudges {
        shown,
        big: count(Kind::Big),
        cold: count(Kind::Cold),
        followed_by_reset: followed,
        followed_rate: followed as f64 / shown as f64,
        judgement: (shown < MIN_NOTICES).then_some(TOO_FEW),
        note: NOTE,
    })
}

/// The nudges block of the text report.
pub(super) fn section(out: &mut String, nudges: Option<&Nudges>) {
    let Some(n) = nudges else {
        return;
    };
    let _ = writeln!(out, "\ncontext notices:");
    let _ = writeln!(
        out,
        "shown: {} (big context: {}, cold cache: {})",
        n.shown, n.big, n.cold
    );
    let _ = writeln!(
        out,
        "followed by a reset in the next {WINDOW} requests: {} of {} ({:.1}%)",
        n.followed_by_reset,
        n.shown,
        100.0 * n.followed_rate
    );
    if let Some(judgement) = n.judgement {
        let _ = writeln!(out, "{judgement}");
    }
    let _ = writeln!(out, "{}", n.note);
}

#[cfg(test)]
mod tests;
