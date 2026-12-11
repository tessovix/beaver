//! The split of the events of one session in one repository into tasks at the commits.

use super::{Commit, Event, Kind, Sums, Task};

/// Splits the events of one (session, repository) into tasks at the commits of the repository.
/// Requests after a commit and before the next prompt count in the task that the commit ended.
pub(super) fn walk(events: &[Event], commits: &[Commit], rework: &[bool], sums: &mut Sums) {
    let mut open: Option<Task> = None;
    let mut tail: Option<usize> = None;
    let mut next = 0;
    for event in events {
        while commits.get(next).is_some_and(|c| c.ts_ms < event.ts_ms) {
            close(&mut open, &mut tail, rework.get(next).copied(), sums);
            next += 1;
        }
        let start = || Task {
            first_ms: event.ts_ms,
            ..Task::default()
        };
        if matches!(event.kind, Kind::Prompt) {
            if open.is_none() {
                open = Some(start());
                tail = None;
            }
            continue;
        }
        let task = match (open.as_mut(), tail) {
            (Some(task), _) => task,
            (None, Some(index)) => &mut sums.passed[index].0,
            (None, None) => open.insert(start()),
        };
        task.last_ms = event.ts_ms;
        match event.kind {
            Kind::Request {
                cost,
                effort,
                output,
            } => {
                let cost = cost.unwrap_or(0.0);
                task.requests += 1;
                task.cost += cost;
                task.output_tokens = task.output_tokens.saturating_add(output);
                if let Some(slot) = effort.and_then(|e| task.efforts.get_mut(e.index())) {
                    *slot = Some(slot.unwrap_or(0.0) + cost);
                }
            }
            Kind::FailureLoop => {
                task.signals += 1;
                task.failure_loops += 1;
            }
            _ => task.signals += 1,
        }
    }
    if next < commits.len() {
        close(&mut open, &mut tail, rework.get(next).copied(), sums);
    }
    if let Some(task) = open.filter(|t| t.requests > 0) {
        sums.no_commit.push(task);
    }
}

/// Ends the open task at a commit. `rework`: the commit is a revert or a fix-up.
fn close(open: &mut Option<Task>, tail: &mut Option<usize>, rework: Option<bool>, sums: &mut Sums) {
    if let Some(task) = open.take().filter(|t| t.requests > 0) {
        sums.passed.push((task, rework.unwrap_or(false)));
        *tail = Some(sums.passed.len() - 1);
    }
}
