//! The A/B test of the effort advice, joined with the tasks. This module has no I/O.

use std::collections::HashSet;

use serde::Serialize;

use super::advice::{Saver, by_session, event_of, session_hashes};
use super::{Task, median};
use crate::saver::{
    AB_MAX_DAYS, AB_MIN_PASSED, AbResult, Arm, ArmNumbers, ShadowEvent, ab_result, advised_for,
};

/// The numbers of both arms and the result.
#[derive(Debug, Serialize)]
pub(in crate::meter) struct AbRow {
    pub(in crate::meter) show: ArmNumbers,
    pub(in crate::meter) control: ArmNumbers,
    pub(in crate::meter) result: AbResult,
    /// The time of the first event with an arm, in Unix milliseconds.
    pub(in crate::meter) started_ms: Option<u64>,
    /// Passed tasks that each arm needs before the result can show.
    pub(in crate::meter) min_passed: u64,
    /// Days after the first event after which the result can show.
    pub(in crate::meter) max_days: u64,
}

/// The tasks of one arm while they are counted.
#[derive(Default)]
struct Tally {
    sessions: HashSet<String>,
    passed: Vec<(f64, bool)>,
    failure_loops: u64,
    no_commit: u64,
    followed: u64,
}

impl Tally {
    fn numbers(&self, priced: bool) -> ArmNumbers {
        let mut costs: Vec<f64> = self.passed.iter().map(|(cost, _)| *cost).collect();
        costs.sort_by(f64::total_cmp);
        let count = costs.len();
        let signals = self.passed.iter().filter(|(_, signal)| *signal).count();
        ArmNumbers {
            sessions: self.sessions.len() as u64,
            passed: count as u64,
            median_cost_usd: (count > 0 && priced).then(|| median(&costs)),
            rework_share: (count > 0).then(|| signals as f64 / count as f64),
            failure_loops: self.failure_loops,
            no_commit: self.no_commit,
            followed: self.followed,
        }
    }

    fn add(&mut self, task: &Task, event: &ShadowEvent) {
        self.failure_loops += task.failure_loops;
        self.followed += u64::from(
            event
                .advised
                .is_some_and(|target| task.efforts[target.index()].is_some()),
        );
    }
}

/// The comparison of the arms. `None`: no event with an arm. A task gets the event of its first
/// prompt, as in the shadow comparison. A task at a level with no lower level has no advice, so
/// it is in no arm.
pub(super) fn join_ab(
    passed: &[(&Task, bool)],
    no_commit: &[Task],
    groups: &[(&str, usize)],
    saver: &Saver,
    priced: bool,
) -> Option<AbRow> {
    let events: Vec<&ShadowEvent> = saver.events.iter().filter(|e| e.arm.is_some()).collect();
    if events.is_empty() && saver.ab_started_ms.is_none() {
        return None;
    }
    let sessions = by_session(events.iter().copied());
    let hashes = session_hashes(groups, saver.salt);
    let mut show = Tally::default();
    let mut control = Tally::default();
    for event in &events {
        match event.arm {
            Some(Arm::Show) => show.sessions.insert(event.session.clone()),
            _ => control.sessions.insert(event.session.clone()),
        };
    }
    let eligible = |task: &Task| -> Option<(&ShadowEvent, bool)> {
        let event = event_of(task, &hashes, &sessions)?;
        event.current.and_then(advised_for)?;
        Some((event, event.arm == Some(Arm::Show)))
    };
    for (task, signal) in passed {
        let Some((event, is_show)) = eligible(task) else {
            continue;
        };
        let tally = if is_show { &mut show } else { &mut control };
        tally.passed.push((task.cost, *signal));
        tally.add(task, event);
    }
    for task in no_commit {
        let Some((event, is_show)) = eligible(task) else {
            continue;
        };
        let tally = if is_show { &mut show } else { &mut control };
        tally.no_commit += 1;
        tally.add(task, event);
    }
    let (show, control) = (show.numbers(priced), control.numbers(priced));
    Some(AbRow {
        result: ab_result(&show, &control, saver.ab_started_ms, saver.now_ms),
        show,
        control,
        started_ms: saver.ab_started_ms,
        min_passed: AB_MIN_PASSED,
        max_days: AB_MAX_DAYS,
    })
}
