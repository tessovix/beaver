//! The result of the A/B test of the effort advice. This module has no I/O.

use serde::{Deserialize, Serialize};

/// Each arm needs this many passed tasks before the result can show.
pub const AB_MIN_PASSED: u64 = 30;
/// The result can also show this many days after the first A/B event.
pub const AB_MAX_DAYS: u64 = 14;
/// "Cheaper": the median cost of the show arm is at most this share of the control arm.
pub const AB_MAX_COST_SHARE: f64 = 0.85;
/// "Cheaper": the rework share of the show arm is at most this much more than the control arm.
pub const AB_MAX_REWORK_RISE: f64 = 0.10;
/// The rule ignores differences smaller than this, which come from the rounding of floats.
const TOLERANCE: f64 = 1e-9;
const DAY_MS: u64 = 86_400_000;

/// The numbers of one arm. The tasks are the tasks that got an event of the arm.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ArmNumbers {
    /// Sessions with an event of the arm.
    pub sessions: u64,
    /// Passed tasks.
    pub passed: u64,
    /// The median cost of a passed task in USD. `None`: no passed task, or no price.
    pub median_cost_usd: Option<f64>,
    /// Passed tasks with a rework signal divided by passed tasks. `None`: no passed task.
    pub rework_share: Option<f64>,
    /// Failure loops in the tasks.
    pub failure_loops: u64,
    /// Tasks with no commit.
    pub no_commit: u64,
    /// Tasks with a request at the advised level after the advice.
    pub followed: u64,
}

/// The result of the test.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbResult {
    /// Too few tasks and too little time.
    #[default]
    Running,
    /// The show arm costs less, with no more rework.
    Cheaper,
    /// The test ended and the show arm does not cost less, or the numbers are not complete.
    NoSaving,
}

impl AbResult {
    /// The name of the result, as in the JSON.
    pub fn name(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Cheaper => "cheaper",
            Self::NoSaving => "no_saving",
        }
    }
}

/// The result. `started_ms`: the time of the first A/B event, in Unix milliseconds.
pub fn ab_result(
    show: &ArmNumbers,
    control: &ArmNumbers,
    started_ms: Option<u64>,
    now_ms: u64,
) -> AbResult {
    let is_full = show.passed >= AB_MIN_PASSED && control.passed >= AB_MIN_PASSED;
    let is_old =
        started_ms.is_some_and(|start| now_ms.saturating_sub(start) >= AB_MAX_DAYS * DAY_MS);
    if !is_full && !is_old {
        return AbResult::Running;
    }
    match (cost_change(show, control), rework_change(show, control)) {
        (Some(cost), Some(rework))
            if cost <= AB_MAX_COST_SHARE - 1.0 + TOLERANCE
                && rework <= AB_MAX_REWORK_RISE + TOLERANCE =>
        {
            AbResult::Cheaper
        }
        _ => AbResult::NoSaving,
    }
}

/// The median cost of the show arm divided by the median cost of the control arm, minus 1.
/// `None`: an arm has no median, or the control median is not above 0.
pub fn cost_change(show: &ArmNumbers, control: &ArmNumbers) -> Option<f64> {
    let (show, control) = (show.median_cost_usd?, control.median_cost_usd?);
    (control > 0.0).then(|| show / control - 1.0)
}

/// The rework share of the show arm minus the share of the control arm. `None`: an arm has none.
pub fn rework_change(show: &ArmNumbers, control: &ArmNumbers) -> Option<f64> {
    Some(show.rework_share? - control.rework_share?)
}
