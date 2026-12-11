//! The events of each session and repository, read from the transcripts.

use std::collections::{HashMap, HashSet};

use super::rework::is_re_edit;
use super::{Event, GitData, Kind, Sums};
use crate::meter::collect::{LOOP_FAILURES, Records};
use crate::meter::summary::{Cost, cost_of};
use crate::meter::trace::{Class, Item, Origin};
use crate::price::Prices;

/// The events of each (session, repository). Each request counts one time.
pub(super) fn events<'a>(
    records: &'a Records,
    prices: &Prices,
    git: &GitData,
    edited: &HashMap<u64, Vec<u64>>,
    sums: &mut Sums,
) -> HashMap<(&'a str, usize), Vec<Event>> {
    let mut groups: HashMap<(&str, usize), Vec<Event>> = HashMap::new();
    let mut seen = HashSet::new();
    let trace = &records.trace;
    for (items, origin) in trace.contexts.iter().zip(&trace.origins) {
        let Some((session, root)) = group_of(origin, git) else {
            continue;
        };
        let list = groups.entry((session, root)).or_default();
        let mut now = 0;
        let mut failures = 0u32;
        for item in items {
            let kind = match item {
                Item::Prompt {
                    interrupt, ts_ms, ..
                } => {
                    now = *ts_ms;
                    if *interrupt {
                        sums.interrupts += 1;
                        Kind::Interrupt
                    } else {
                        Kind::Prompt
                    }
                }
                Item::Request(key) => {
                    let Some(request) = records.request(key) else {
                        continue;
                    };
                    now = request.ts_ms;
                    if !seen.insert(key) {
                        continue;
                    }
                    let cost = cost_of(prices, request).map(Cost::total);
                    sums.priced |= cost.is_some();
                    Kind::Request {
                        cost,
                        effort: request.effort,
                        output: request.tokens.output(),
                    }
                }
                Item::Call {
                    class,
                    target,
                    ts_ms,
                    ..
                } => {
                    now = *ts_ms;
                    let file = target.filter(|_| *class == Class::Edit).map(|t| t.file);
                    if !file.is_some_and(|file| is_re_edit(edited, file, now)) {
                        continue;
                    }
                    sums.re_edits += 1;
                    Kind::ReEdit
                }
                Item::Result { failed, .. } => {
                    failures = if *failed {
                        failures.saturating_add(1)
                    } else {
                        0
                    };
                    if failures != LOOP_FAILURES {
                        continue;
                    }
                    sums.failure_loops += 1;
                    Kind::FailureLoop
                }
                Item::Compaction { .. } => continue,
            };
            list.push(Event { ts_ms: now, kind });
        }
    }
    groups
}

/// The session and the repository index of a transcript, if git gave data for its directory.
fn group_of<'a>(origin: &'a Origin, git: &GitData) -> Option<(&'a str, usize)> {
    let root = git.root_of.get(origin.cwd.as_deref()?)?;
    Some((origin.session.as_deref()?, *root))
}
