//! Task groups and rework signals of the Claude Code logs. A task is the requests of one session in
//! one git repository, from the first prompt after a commit to the next commit of that repository.
//!
//! This module has no I/O: [`git`] gives the commits. The output holds counts and costs only.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::collect::{LOOP_FAILURES, Records};
use super::summary::{Cost, cost_of};
use super::trace::{Class, Item, Origin};
use crate::price::Prices;
use rework::{edit_index, is_re_edit, rework_flags};

pub(super) mod git;
mod rework;

#[cfg(test)]
mod rework_tests;
#[cfg(test)]
mod tests;

/// The rework window: 24 hours in milliseconds.
pub(super) const REWORK_WINDOW_MS: u64 = 86_400_000;

/// One commit of a repository. It holds no subject and no path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Commit {
    /// The time of the commit, in Unix milliseconds.
    pub(super) ts_ms: u64,
    /// Salted hashes of the absolute paths of the changed files.
    pub(super) files: Vec<u64>,
    /// True: the subject starts with `Revert "`.
    pub(super) is_revert: bool,
    /// True: the subject starts with `fix:` or `fix(`, a Conventional Commits fix.
    pub(super) is_fix: bool,
}

/// The commits of the repositories of the transcripts.
#[derive(Debug, Default)]
pub(super) struct GitData {
    /// The start of the period, in Unix milliseconds. Older commits only help the rework test.
    pub(super) since_ms: u64,
    /// The index in `commits` of the repository of each working directory with git data.
    pub(super) root_of: HashMap<String, usize>,
    /// The commits of each repository, oldest first.
    pub(super) commits: Vec<Vec<Commit>>,
    /// Working directories with no git data: no repository, no git, a timeout, or over the limit.
    pub(super) without_data: u64,
}

/// The tasks and rework signals of one breakdown.
#[derive(Debug, Default, Serialize)]
pub(super) struct TaskRow {
    /// Tasks that end with a commit.
    pub(super) passed: u64,
    /// Tasks that are still open at the end of the period.
    pub(super) no_commit: u64,
    /// `None`: no request has a price.
    pub(super) passed_cost_usd: Option<f64>,
    pub(super) median_passed_cost_usd: Option<f64>,
    pub(super) mean_passed_cost_usd: Option<f64>,
    pub(super) no_commit_cost_usd: Option<f64>,
    /// Edits of a file that a commit changed in the 24 hours before the edit.
    pub(super) re_edits: u64,
    pub(super) failure_loops: u64,
    pub(super) user_interrupts: u64,
    /// Commits of the period with a `Revert "` subject, or fix commits that change a file of a
    /// commit of the 24 hours before.
    pub(super) revert_or_fixup_commits: u64,
    /// Passed tasks with at least one rework signal.
    pub(super) passed_with_signal: u64,
    /// Repositories with git data.
    pub(super) repos: u64,
    /// Working directories with no git data.
    pub(super) cwds_without_git_data: u64,
}

/// One event of a session in a repository.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Prompt,
    Request(Option<f64>),
    Interrupt,
    ReEdit,
    FailureLoop,
}

#[derive(Debug, Clone, Copy)]
struct Event {
    ts_ms: u64,
    kind: Kind,
}

/// A task while it grows.
#[derive(Debug, Default)]
struct Task {
    requests: u64,
    cost: f64,
    signals: u64,
}

/// The sums of all tasks.
#[derive(Default)]
struct Sums {
    /// Passed tasks, and true if the commit that ends a task is a revert or a fix-up.
    passed: Vec<(Task, bool)>,
    no_commit: u64,
    no_commit_cost: f64,
    priced: bool,
    re_edits: u64,
    failure_loops: u64,
    interrupts: u64,
}

/// The tasks and rework signals of the transcripts in `records`, with the commits of `git`.
pub(super) fn summarize(records: &Records, prices: &Prices, git: &GitData) -> TaskRow {
    let edited = edit_index(&git.commits);
    let rework: Vec<Vec<bool>> = git.commits.iter().map(|c| rework_flags(c)).collect();
    let mut sums = Sums::default();
    let groups = events(records, prices, git, &edited, &mut sums);
    for ((_, root), mut list) in groups {
        list.sort_by_key(|event| event.ts_ms);
        let (Some(commits), Some(flags)) = (git.commits.get(root), rework.get(root)) else {
            continue;
        };
        walk(&list, commits, flags, &mut sums);
    }
    let reworked = git
        .commits
        .iter()
        .zip(&rework)
        .flat_map(|(commits, flags)| commits.iter().zip(flags))
        .filter(|(commit, rework)| **rework && commit.ts_ms >= git.since_ms)
        .count();
    row(sums, reworked as u64, git)
}

/// The events of each (session, repository). Each request counts one time.
fn events<'a>(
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
                    Kind::Request(cost)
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

/// Splits the events of one (session, repository) into tasks at the commits of the repository.
/// Requests after a commit and before the next prompt count in the task that the commit ended.
fn walk(events: &[Event], commits: &[Commit], rework: &[bool], sums: &mut Sums) {
    let mut open: Option<Task> = None;
    let mut tail: Option<usize> = None;
    let mut next = 0;
    for event in events {
        while commits.get(next).is_some_and(|c| c.ts_ms < event.ts_ms) {
            close(&mut open, &mut tail, rework.get(next).copied(), sums);
            next += 1;
        }
        if matches!(event.kind, Kind::Prompt) {
            if open.is_none() {
                open = Some(Task::default());
                tail = None;
            }
            continue;
        }
        let task = match (open.as_mut(), tail) {
            (Some(task), _) => task,
            (None, Some(index)) => &mut sums.passed[index].0,
            (None, None) => open.insert(Task::default()),
        };
        match event.kind {
            Kind::Request(cost) => {
                task.requests += 1;
                task.cost += cost.unwrap_or(0.0);
            }
            _ => task.signals += 1,
        }
    }
    if next < commits.len() {
        close(&mut open, &mut tail, rework.get(next).copied(), sums);
    }
    if let Some(task) = open.filter(|t| t.requests > 0) {
        sums.no_commit += 1;
        sums.no_commit_cost += task.cost;
    }
}

/// Ends the open task at a commit. `rework`: the commit is a revert or a fix-up.
fn close(open: &mut Option<Task>, tail: &mut Option<usize>, rework: Option<bool>, sums: &mut Sums) {
    if let Some(task) = open.take().filter(|t| t.requests > 0) {
        sums.passed.push((task, rework.unwrap_or(false)));
        *tail = Some(sums.passed.len() - 1);
    }
}

fn row(sums: Sums, reworked: u64, git: &GitData) -> TaskRow {
    let mut costs: Vec<f64> = sums.passed.iter().map(|(task, _)| task.cost).collect();
    costs.sort_by(f64::total_cmp);
    let passed = costs.len() as u64;
    let total: f64 = costs.iter().sum();
    let priced = |count: u64, usd: f64| (count == 0 || sums.priced).then_some(usd);
    let stat = |usd: f64| (passed > 0 && sums.priced).then_some(usd);
    TaskRow {
        passed,
        no_commit: sums.no_commit,
        passed_cost_usd: priced(passed, total),
        median_passed_cost_usd: stat(median(&costs)),
        mean_passed_cost_usd: stat(total / passed.max(1) as f64),
        no_commit_cost_usd: priced(sums.no_commit, sums.no_commit_cost),
        re_edits: sums.re_edits,
        failure_loops: sums.failure_loops,
        user_interrupts: sums.interrupts,
        revert_or_fixup_commits: reworked,
        passed_with_signal: sums
            .passed
            .iter()
            .filter(|(task, flag)| task.signals > 0 || *flag)
            .count() as u64,
        repos: git.commits.len() as u64,
        cwds_without_git_data: git.without_data,
    }
}

/// The median of sorted values. 0 for no values.
fn median(sorted: &[f64]) -> f64 {
    let middle = sorted.len() / 2;
    match sorted.len() {
        0 => 0.0,
        n if n % 2 == 1 => sorted[middle],
        _ => (sorted[middle - 1] + sorted[middle]) / 2.0,
    }
}
