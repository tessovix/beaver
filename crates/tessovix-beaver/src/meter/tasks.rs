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
use crate::saver::EffortStats;
use advice::{Saver, ShadowRow, join, stats_of};
use effort::{EffortRow, LEVELS, by_effort};
use rework::{edit_index, is_re_edit, rework_flags};
use split::walk;

pub(super) mod advice;
pub(super) mod effort;
pub(super) mod git;
mod rework;
mod split;

#[cfg(test)]
mod advice_tests;
#[cfg(test)]
mod effort_tests;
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
    /// The root path of each repository of `commits`. It never goes into the output.
    pub(super) roots: Vec<String>,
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
    /// The task numbers of each effort level that has a task.
    pub(super) by_effort: Vec<EffortRow>,
    /// The shadow events of the effort saver joined with the tasks. `None`: no event.
    pub(super) effort_shadow: Option<ShadowRow>,
}

/// One event of a session in a repository.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Prompt,
    Request {
        cost: Option<f64>,
        effort: Option<effort::Effort>,
        output: u64,
    },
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
    /// The cost of the requests of each effort level. `None`: no request of that level.
    efforts: [Option<f64>; LEVELS],
    output_tokens: u64,
    /// The index of the (session, repository) of the task in the list of [`summarize`].
    group: usize,
    /// The time of the first event and of the last request or signal, in Unix milliseconds.
    first_ms: u64,
    last_ms: u64,
}

/// The sums of all tasks.
#[derive(Default)]
struct Sums {
    /// Passed tasks, and true if the commit that ends a task is a revert or a fix-up.
    passed: Vec<(Task, bool)>,
    no_commit: Vec<Task>,
    priced: bool,
    re_edits: u64,
    failure_loops: u64,
    interrupts: u64,
}

/// The task numbers, and the numbers for the effort saver if the run has a [`Saver`].
pub(super) struct Summary {
    pub(super) row: TaskRow,
    pub(super) stats: Option<EffortStats>,
}

/// The tasks and rework signals of the transcripts in `records`, with the commits of `git`.
pub(super) fn summarize(
    records: &Records,
    prices: &Prices,
    git: &GitData,
    saver: Option<&Saver>,
) -> Summary {
    let edited = edit_index(&git.commits);
    let rework: Vec<Vec<bool>> = git.commits.iter().map(|c| rework_flags(c)).collect();
    let mut sums = Sums::default();
    let groups = events(records, prices, git, &edited, &mut sums);
    let mut keys = Vec::with_capacity(groups.len());
    for ((session, root), mut list) in groups {
        list.sort_by_key(|event| event.ts_ms);
        let (Some(commits), Some(flags)) = (git.commits.get(root), rework.get(root)) else {
            continue;
        };
        let start = sums.passed.len();
        walk(&list, commits, flags, &mut sums);
        for (task, _) in sums.passed.iter_mut().skip(start) {
            task.group = keys.len();
        }
        keys.push((session, root));
    }
    let reworked = git
        .commits
        .iter()
        .zip(&rework)
        .flat_map(|(commits, flags)| commits.iter().zip(flags))
        .filter(|(commit, rework)| **rework && commit.ts_ms >= git.since_ms)
        .count();
    row(sums, reworked as u64, git, &keys, saver)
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

fn row(
    sums: Sums,
    reworked: u64,
    git: &GitData,
    keys: &[(&str, usize)],
    saver: Option<&Saver>,
) -> Summary {
    let signals: Vec<(&Task, bool)> = sums
        .passed
        .iter()
        .map(|(task, flag)| (task, task.signals > 0 || *flag))
        .collect();
    let stats = saver.map(|saver| stats_of(&signals, keys, git, saver, sums.priced));
    let effort_shadow = saver.and_then(|saver| join(&signals, keys, saver, sums.priced));
    let mut costs: Vec<f64> = sums.passed.iter().map(|(task, _)| task.cost).collect();
    costs.sort_by(f64::total_cmp);
    let passed = costs.len() as u64;
    let total: f64 = costs.iter().sum();
    let no_commit = sums.no_commit.len() as u64;
    let no_commit_cost = sums.no_commit.iter().map(|task| task.cost).sum();
    let priced = |count: u64, usd: f64| (count == 0 || sums.priced).then_some(usd);
    let stat = |usd: f64| (passed > 0 && sums.priced).then_some(usd);
    let row = TaskRow {
        passed,
        no_commit,
        passed_cost_usd: priced(passed, total),
        median_passed_cost_usd: stat(median(&costs)),
        mean_passed_cost_usd: stat(total / passed.max(1) as f64),
        no_commit_cost_usd: priced(no_commit, no_commit_cost),
        re_edits: sums.re_edits,
        failure_loops: sums.failure_loops,
        user_interrupts: sums.interrupts,
        revert_or_fixup_commits: reworked,
        passed_with_signal: signals.iter().filter(|(_, signal)| *signal).count() as u64,
        repos: git.commits.len() as u64,
        cwds_without_git_data: git.without_data,
        by_effort: by_effort(&signals, &sums.no_commit, sums.priced),
        effort_shadow,
    };
    Summary { row, stats }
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
