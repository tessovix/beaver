//! The rule of the effort saver, and the numbers that it reads. This module has no I/O.

use serde::{Deserialize, Serialize};

use crate::meter::Effort;

/// The fewest passed tasks at the advised effort for a tested advice. With fewer, the advice is
/// untested.
pub const MIN_ADVISED_TASKS: u64 = 20;
/// The fewest passed tasks at the current effort that the rule needs.
pub const MIN_CURRENT_TASKS: u64 = 5;
/// The median cost of the current level must be this many times the median cost of the advised level.
pub const MIN_COST_RATIO: f64 = 1.5;
/// The rework share of the advised level can be at most this much more than the current level.
pub const MAX_REWORK_RISE: f64 = 0.10;
/// Older numbers give no advice: 7 days in milliseconds.
pub const MAX_STATS_AGE_MS: u64 = 7 * 86_400_000;
/// The rule ignores differences smaller than this, which come from the rounding of floats.
const TOLERANCE: f64 = 1e-9;

/// The level that the rule advises for `from`: the next level below. `Low` has none.
pub fn advised_for(from: Effort) -> Option<Effort> {
    match from {
        Effort::Low => None,
        Effort::Medium => Some(Effort::Low),
        Effort::High => Some(Effort::Medium),
        Effort::Xhigh => Some(Effort::High),
        Effort::Max => Some(Effort::Xhigh),
    }
}

/// The passed tasks of one effort level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelStats {
    /// The effort level.
    pub effort: Effort,
    /// Tasks that end with a commit.
    pub passed: u64,
    /// The median cost of a passed task in USD. `None`: no request has a price.
    pub median_cost_usd: Option<f64>,
    /// Passed tasks with a rework signal divided by passed tasks.
    pub rework_share: f64,
}

/// The effort levels of one repository.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoStats {
    /// The salted hash of the path of the repository root.
    pub repo: String,
    /// The levels with a passed task.
    pub levels: Vec<LevelStats>,
}

/// The effort numbers of the last breakdown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffortStats {
    /// The time of the write, in Unix milliseconds.
    pub written_ms: u64,
    /// The levels of all repositories.
    pub all: Vec<LevelStats>,
    /// The levels of each repository.
    pub repos: Vec<RepoStats>,
}

impl EffortStats {
    /// True if the numbers have the repository with the salted hash `repo`.
    pub fn has_repo(&self, repo: &str) -> bool {
        self.repos.iter().any(|stats| stats.repo == repo)
    }

    /// The levels of the repository `repo`. A missing repository gives the levels of all.
    pub fn levels_of(&self, repo: Option<&str>) -> &[LevelStats] {
        repo.and_then(|repo| self.repos.iter().find(|stats| stats.repo == repo))
            .map_or(&self.all, |stats| &stats.levels)
    }
}

/// The advice to use a lower effort.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Advice {
    /// The current level.
    pub from: Effort,
    /// The advised level.
    pub to: Effort,
    /// The median cost of the current level divided by the median cost of the advised level.
    /// `None`: an untested advice. The advised level has too few passed tasks to compare.
    pub cost_ratio: Option<f64>,
}

/// Why the rule gives no advice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoAdvice {
    /// The transcript shows no effort level.
    NoEffort,
    /// The current level is the lowest level, so no lower level exists.
    AlreadyLowest,
    /// No numbers, or no numbers for the current level.
    NoStats,
    /// The numbers are older than 7 days.
    OldStats,
    /// Too few passed tasks at the current level.
    FewCurrentTasks,
    /// A level has no cost.
    NoCost,
    /// The advised level does not cost much less.
    SmallSaving,
    /// The advised level has more rework.
    MoreRework,
}

/// One run of the rule in shadow mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowEvent {
    /// The time of the run, in Unix milliseconds.
    pub ts_ms: u64,
    /// The salted hash of the session id.
    pub session: String,
    /// The effort level of the session.
    pub current: Option<Effort>,
    /// The advised level. `None`: no advice.
    pub advised: Option<Effort>,
    /// Why there is no advice. `None`: an advice.
    pub reason: Option<NoAdvice>,
    /// True for an untested advice. Older records have no field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untested: bool,
    /// The arm of the session in the A/B test. Records of other modes have no field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<super::Arm>,
    /// True if the hook showed the advice line in this run. Older records have no field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shown: bool,
}

impl ShadowEvent {
    /// The event of the result of [`advise`].
    pub fn new(
        ts_ms: u64,
        session: String,
        current: Option<Effort>,
        result: &Result<Advice, NoAdvice>,
    ) -> Self {
        Self {
            ts_ms,
            session,
            current,
            advised: result.as_ref().ok().map(|advice| advice.to),
            reason: result.as_ref().err().copied(),
            untested: result
                .as_ref()
                .is_ok_and(|advice| advice.cost_ratio.is_none()),
            arm: None,
            shown: false,
        }
    }

    /// The same event with the arm of the A/B test and the result of the display.
    pub fn with_arm(self, arm: super::Arm, shown: bool) -> Self {
        Self {
            arm: Some(arm),
            shown,
            ..self
        }
    }
}

/// The advice for a session at the level `current`. `repo` is the salted hash of the repository
/// root of the session. A repository with no numbers uses the numbers of all repositories. If the
/// advised level has too few passed tasks, the advice is untested: only a test can show its cost.
pub fn advise(
    current: Option<Effort>,
    stats: Option<&EffortStats>,
    repo: Option<&str>,
    now_ms: u64,
) -> Result<Advice, NoAdvice> {
    let from = current.ok_or(NoAdvice::NoEffort)?;
    let to = advised_for(from).ok_or(NoAdvice::AlreadyLowest)?;
    let stats = stats.ok_or(NoAdvice::NoStats)?;
    if now_ms.saturating_sub(stats.written_ms) > MAX_STATS_AGE_MS {
        return Err(NoAdvice::OldStats);
    }
    let levels = stats.levels_of(repo);
    let level = |effort| levels.iter().find(|stats| stats.effort == effort);
    let current = level(from).ok_or(NoAdvice::NoStats)?;
    if current.passed < MIN_CURRENT_TASKS {
        return Err(NoAdvice::FewCurrentTasks);
    }
    let Some(advised) = level(to).filter(|advised| advised.passed >= MIN_ADVISED_TASKS) else {
        return Ok(Advice {
            from,
            to,
            cost_ratio: None,
        });
    };
    let (Some(advised_cost), Some(current_cost)) =
        (advised.median_cost_usd, current.median_cost_usd)
    else {
        return Err(NoAdvice::NoCost);
    };
    if advised_cost <= 0.0 {
        return Err(NoAdvice::NoCost);
    }
    let cost_ratio = current_cost / advised_cost;
    if cost_ratio + TOLERANCE < MIN_COST_RATIO {
        return Err(NoAdvice::SmallSaving);
    }
    if advised.rework_share > current.rework_share + MAX_REWORK_RISE + TOLERANCE {
        return Err(NoAdvice::MoreRework);
    }
    Ok(Advice {
        from,
        to,
        cost_ratio: Some(cost_ratio),
    })
}
