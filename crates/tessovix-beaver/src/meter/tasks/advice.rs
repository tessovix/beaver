//! The effort saver in the breakdown: the numbers for the hook, and the shadow events joined with
//! the tasks. This module has no I/O.

use std::collections::HashMap;

use serde::Serialize;

use super::effort::{Effort, EffortRow, by_effort};
use super::{GitData, Task, median};
use crate::profile::salted_hash;
use crate::saver::{
    EffortStats, LevelStats, RepoStats, ShadowEvent, ShadowSummary, advised_for, summarize_shadow,
};

/// A shadow event can come this many milliseconds before the first prompt line of its task.
pub(super) const SLACK_MS: u64 = 10_000;

/// What the breakdown needs for the effort saver.
pub(in crate::meter) struct Saver<'a> {
    /// The salt of the hook.
    pub(in crate::meter) salt: &'a str,
    /// The shadow events of the period, the oldest first.
    pub(in crate::meter) events: &'a [ShadowEvent],
    /// The time now, in Unix milliseconds.
    pub(in crate::meter) now_ms: u64,
    /// The time of the first event with an arm, in Unix milliseconds. It can be before the period.
    pub(in crate::meter) ab_started_ms: Option<u64>,
}

/// The passed tasks of one group of the shadow comparison.
#[derive(Debug, Default, Serialize)]
pub(in crate::meter) struct ShadowGroup {
    pub(in crate::meter) passed: u64,
    /// `None`: no passed task, or no request has a price.
    pub(in crate::meter) median_cost_usd: Option<f64>,
    /// Passed tasks with a rework signal divided by passed tasks. `None`: no passed task.
    pub(in crate::meter) rework_share: Option<f64>,
}

/// The shadow events joined with the passed tasks. A task gets the event of its first prompt.
#[derive(Debug, Default, Serialize)]
pub(in crate::meter) struct ShadowRow {
    /// Shadow events of the period.
    pub(in crate::meter) events: u64,
    /// Tasks at a level that has a lower level, with an advice.
    pub(in crate::meter) advised: ShadowGroup,
    /// Tasks at a level that has a lower level, with no advice.
    pub(in crate::meter) not_advised: ShadowGroup,
    /// Advised tasks with a request at the advised level of their event.
    pub(in crate::meter) advice_followed: u64,
    /// All events of the period, counted by outcome.
    pub(in crate::meter) shadow_summary: ShadowSummary,
}

/// The numbers for the hook: the levels of all repositories and of each repository. `groups`:
/// the (session, repository index) of each task group.
pub(super) fn stats_of(
    passed: &[(&Task, bool)],
    groups: &[(&str, usize)],
    git: &GitData,
    saver: &Saver,
    priced: bool,
) -> EffortStats {
    let repos = git
        .roots
        .iter()
        .enumerate()
        .map(|(root, path)| {
            let tasks: Vec<(&Task, bool)> = passed
                .iter()
                .filter(|(task, _)| groups.get(task.group).is_some_and(|g| g.1 == root))
                .copied()
                .collect();
            RepoStats {
                repo: salted_hash(saver.salt, path),
                levels: levels(&by_effort(&tasks, &[], priced)),
            }
        })
        .collect();
    EffortStats {
        written_ms: saver.now_ms,
        all: levels(&by_effort(passed, &[], priced)),
        repos,
    }
}

fn levels(rows: &[EffortRow]) -> Vec<LevelStats> {
    rows.iter()
        .filter_map(|row| {
            Some(LevelStats {
                effort: Effort::parse(row.effort)?,
                passed: row.passed,
                median_cost_usd: row.median_passed_cost_usd,
                rework_share: row.passed_with_signal_share?,
            })
        })
        .collect()
}

/// The shadow comparison. `None`: no event.
pub(super) fn join(
    passed: &[(&Task, bool)],
    groups: &[(&str, usize)],
    saver: &Saver,
    priced: bool,
) -> Option<ShadowRow> {
    if saver.events.is_empty() {
        return None;
    }
    let by_session = by_session(saver.events.iter());
    let hashes = session_hashes(groups, saver.salt);
    let (mut advised, mut plain, mut followed) = (Vec::new(), Vec::new(), 0);
    for (task, signal) in passed {
        let Some(event) = event_of(task, &hashes, &by_session) else {
            continue;
        };
        if event.current.and_then(advised_for).is_none() {
            continue;
        }
        match event.advised {
            Some(target) => {
                advised.push((task.cost, *signal));
                followed += u64::from(task.efforts[target.index()].is_some());
            }
            None => plain.push((task.cost, *signal)),
        }
    }
    Some(ShadowRow {
        events: saver.events.len() as u64,
        advised: group(advised, priced),
        not_advised: group(plain, priced),
        advice_followed: followed,
        shadow_summary: summarize_shadow(saver.events),
    })
}

/// The events by session hash, each list with the oldest event first.
pub(super) fn by_session<'a>(
    events: impl Iterator<Item = &'a ShadowEvent>,
) -> HashMap<&'a str, Vec<&'a ShadowEvent>> {
    let mut by_session: HashMap<&str, Vec<&ShadowEvent>> = HashMap::new();
    for event in events {
        by_session.entry(&event.session).or_default().push(event);
    }
    for list in by_session.values_mut() {
        list.sort_by_key(|event| event.ts_ms);
    }
    by_session
}

/// The salted hash of the session of each task group.
pub(super) fn session_hashes(groups: &[(&str, usize)], salt: &str) -> Vec<String> {
    groups
        .iter()
        .map(|(session, _)| salted_hash(salt, session))
        .collect()
}

/// The event of a task: the first event of its session in the time of the task.
pub(super) fn event_of<'a>(
    task: &Task,
    hashes: &[String],
    by_session: &HashMap<&str, Vec<&'a ShadowEvent>>,
) -> Option<&'a ShadowEvent> {
    hashes
        .get(task.group)
        .and_then(|hash| by_session.get(hash.as_str()))
        .and_then(|list| first_in(list, task))
}

/// The first event of the session in the time of the task.
fn first_in<'a>(list: &[&'a ShadowEvent], task: &Task) -> Option<&'a ShadowEvent> {
    list.iter()
        .find(|event| {
            event.ts_ms.saturating_add(SLACK_MS) >= task.first_ms && event.ts_ms <= task.last_ms
        })
        .copied()
}

fn group(mut tasks: Vec<(f64, bool)>, priced: bool) -> ShadowGroup {
    let count = tasks.len() as u64;
    let has = count > 0;
    let signals = tasks.iter().filter(|(_, signal)| *signal).count();
    tasks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let costs: Vec<f64> = tasks.iter().map(|(cost, _)| *cost).collect();
    ShadowGroup {
        passed: count,
        median_cost_usd: (has && priced).then(|| median(&costs)),
        rework_share: has.then(|| signals as f64 / count as f64),
    }
}
