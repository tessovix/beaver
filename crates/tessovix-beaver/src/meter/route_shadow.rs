//! The subagent route in shadow mode: what Beaver would pick for each `Agent` call, from the
//! route file in the data directory.
//!
//! Definitions:
//! - A record is one `Agent` call that the hook saw. The file has counts and fixed names only.
//! - An advice is cheaper if it is Haiku or Sonnet and the caller's model costs more. A caller
//!   that set no model uses the model of the main session, which counts as the dearer one.
//! - A caller model that Beaver does not know (`other`) never counts as dearer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use serde::Serialize;

use crate::route::{Advice, RouteEvent, read_route, route_path, summarize_route};

/// The counts of the route file in a period.
#[derive(Debug, Serialize)]
pub(super) struct RouteShadow {
    /// The records in the period.
    pub(super) records: u64,
    /// The sessions that have a record.
    pub(super) sessions: u64,
    /// The records for each kind of task.
    pub(super) by_kind: BTreeMap<String, u64>,
    /// The records for each advised model.
    pub(super) by_advice: BTreeMap<String, u64>,
    /// The records whose advice is cheaper than the model of the caller.
    pub(super) cheaper: u64,
    /// `cheaper` over `records`.
    pub(super) cheaper_share: f64,
}

/// The cost rank of a model alias. `None`: Beaver cannot rank it.
fn rank(alias: &str) -> Option<u8> {
    match alias {
        "haiku" => Some(0),
        "sonnet" => Some(1),
        "opus" | "fable" => Some(2),
        _ => None,
    }
}

fn is_cheaper(event: &RouteEvent) -> bool {
    let advised = match event.advised {
        Advice::Haiku => 0,
        Advice::Sonnet => 1,
        Advice::KeepMain => return false,
    };
    match event.explicit_model.as_deref() {
        None => true,
        Some(alias) => rank(alias).is_some_and(|caller| caller > advised),
    }
}

/// The counts of the records from `since_ms`. `None` if the file has no record in the period.
pub(super) fn of_dir(dir: &Path, since_ms: u64) -> Option<RouteShadow> {
    let mut events = read_route(&route_path(dir));
    events.retain(|event| event.ts_ms >= since_ms);
    of_events(&events)
}

fn of_events(events: &[RouteEvent]) -> Option<RouteShadow> {
    if events.is_empty() {
        return None;
    }
    let records = events.len() as u64;
    let sessions: BTreeSet<&str> = events.iter().map(|e| e.session.as_str()).collect();
    let cheaper = events.iter().filter(|e| is_cheaper(e)).count() as u64;
    let summary = summarize_route(events);
    Some(RouteShadow {
        records,
        sessions: sessions.len() as u64,
        by_kind: summary.by_kind,
        by_advice: summary.by_advice,
        cheaper,
        cheaper_share: cheaper as f64 / records as f64,
    })
}

fn counts(map: &BTreeMap<String, u64>) -> String {
    let list: Vec<String> = map.iter().map(|(k, n)| format!("{k} {n}")).collect();
    list.join(", ")
}

/// The text section. It writes nothing if there is no record.
pub(super) fn section(out: &mut String, route: Option<&RouteShadow>) {
    let Some(route) = route else {
        return;
    };
    let _ = writeln!(out, "\nsubagent route (shadow, no change to any call)");
    let _ = writeln!(
        out,
        "records: {}, sessions: {}",
        route.records, route.sessions
    );
    let _ = writeln!(out, "kinds: {}", counts(&route.by_kind));
    let _ = writeln!(out, "advised models: {}", counts(&route.by_advice));
    let _ = writeln!(
        out,
        "advice cheaper than the caller's model: {} of {} ({:.1}%)",
        route.cheaper,
        route.records,
        100.0 * route.cheaper_share
    );
}

#[cfg(test)]
mod tests;
