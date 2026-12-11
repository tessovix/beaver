//! The reasoning effort of the requests of Claude Code, and the task numbers of each level.

use serde::{Deserialize, Serialize};

use super::{Task, median};

/// The `effort` level of an assistant line of Claude Code, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// `low`.
    Low,
    /// `medium`.
    Medium,
    /// `high`.
    High,
    /// `xhigh`.
    Xhigh,
    /// `max`.
    Max,
}

/// The number of effort levels.
pub(super) const LEVELS: usize = 5;
/// The names of the levels, in the order of [`Effort`], then the name of a task with no level.
const NAMES: [&str; LEVELS + 1] = ["low", "medium", "high", "xhigh", "max", "unknown"];

impl Effort {
    const ALL: [Self; LEVELS] = [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];

    /// The level of a log value. Another string gives `None`: Beaver keeps no free text.
    pub(in crate::meter) fn parse(text: &str) -> Option<Self> {
        NAMES
            .iter()
            .take(LEVELS)
            .position(|name| *name == text)
            .and_then(|index| Self::ALL.get(index).copied())
    }

    /// The name of the level, as in the log: "low" to "max".
    pub fn name(self) -> &'static str {
        NAMES[self.index()]
    }

    pub(super) fn index(self) -> usize {
        self as usize
    }
}

/// The task numbers of one effort level.
#[derive(Debug, Serialize)]
pub(in crate::meter) struct EffortRow {
    /// "low" to "max", or "unknown": no request of the task has a level.
    pub(in crate::meter) effort: &'static str,
    pub(in crate::meter) passed: u64,
    pub(in crate::meter) no_commit: u64,
    /// `None`: no passed task, or no request has a price.
    pub(in crate::meter) median_passed_cost_usd: Option<f64>,
    pub(in crate::meter) mean_passed_cost_usd: Option<f64>,
    /// Passed tasks with a rework signal divided by passed tasks. `None`: no passed task.
    pub(in crate::meter) passed_with_signal_share: Option<f64>,
    /// Output tokens of the passed tasks divided by passed tasks. `None`: no passed task.
    pub(in crate::meter) mean_output_tokens: Option<u64>,
}

/// The effort of a task: the level with the largest cost of its requests. A tie goes to the
/// higher level. `None`: no request has a level.
pub(super) fn level_of(task: &Task) -> Option<Effort> {
    let mut best: Option<(Effort, f64)> = None;
    for (effort, cost) in Effort::ALL.iter().zip(task.efforts) {
        let Some(cost) = cost else {
            continue;
        };
        if best.is_none_or(|(_, top)| cost >= top) {
            best = Some((*effort, cost));
        }
    }
    best.map(|(effort, _)| effort)
}

/// The rows of each level that has a task, low to max, then unknown. `passed`: each passed task
/// and true if it has a rework signal.
pub(super) fn by_effort(
    passed: &[(&Task, bool)],
    no_commit: &[Task],
    priced: bool,
) -> Vec<EffortRow> {
    let slot = |task: &Task| level_of(task).map_or(LEVELS, Effort::index);
    (0..=LEVELS)
        .filter_map(|index| {
            let mut costs = Vec::new();
            let (mut signals, mut output) = (0u64, 0u64);
            for (task, signal) in passed.iter().filter(|(task, _)| slot(task) == index) {
                costs.push(task.cost);
                signals += u64::from(*signal);
                output = output.saturating_add(task.output_tokens);
            }
            let open = no_commit.iter().filter(|task| slot(task) == index).count() as u64;
            let count = costs.len() as u64;
            if count == 0 && open == 0 {
                return None;
            }
            costs.sort_by(f64::total_cmp);
            let total: f64 = costs.iter().sum();
            let has = count > 0;
            Some(EffortRow {
                effort: NAMES[index],
                passed: count,
                no_commit: open,
                median_passed_cost_usd: (has && priced).then(|| median(&costs)),
                mean_passed_cost_usd: (has && priced).then(|| total / count as f64),
                passed_with_signal_share: has.then(|| signals as f64 / count as f64),
                mean_output_tokens: has.then(|| output / count),
            })
        })
        .collect()
}
