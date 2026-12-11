//! The saver part of the usage report: counts of notices and of the effort advice, and the A/B
//! result in steps. It holds counts and fixed names only. It holds no cost and no id.

use serde::{Deserialize, Serialize};

use super::bucket::{cost_change, rework_change};
use crate::saver::rework_change as raw_rework_change;
use crate::saver::{AbResult, ArmNumbers, EffortMode, cost_change as raw_cost_change};

/// The largest integer that the server accepts: 2^53 - 1.
const MAX_COUNT: u64 = (1 << 53) - 1;

/// The numbers of the context notices of the report week.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub(super) struct NoticeCounts {
    #[serde(default)]
    pub(super) big: u64,
    #[serde(default)]
    pub(super) cold: u64,
    #[serde(default)]
    pub(super) followed_by_reset: u64,
}

/// The effort events of the report week, by outcome.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EffortCounts {
    pub(super) advised: u64,
    pub(super) untested: u64,
    pub(super) no_advice: u64,
}

/// The A/B numbers of the report week. `result` is the result of the breakdown.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub(super) struct AbNumbers {
    #[serde(default)]
    pub(super) show: ArmNumbers,
    #[serde(default)]
    pub(super) control: ArmNumbers,
    #[serde(default)]
    pub(super) result: AbResult,
}

/// What the report needs for the savers.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SaverFacts {
    pub(super) notices: NoticeCounts,
    pub(super) mode: EffortMode,
    pub(super) effort: EffortCounts,
    /// `None`: the mode is not `ab` and no event of the week has an arm.
    pub(super) ab: Option<AbNumbers>,
}

#[derive(Debug, Serialize)]
pub(super) struct Savers {
    notices: Notices,
    effort: Effort,
}

#[derive(Debug, Serialize)]
struct Notices {
    big: u64,
    cold: u64,
    followed_by_reset: u64,
}

#[derive(Debug, Serialize)]
struct Effort {
    mode: &'static str,
    advised: u64,
    untested: u64,
    no_advice: u64,
    ab: Option<Ab>,
}

#[derive(Debug, Serialize)]
struct Ab {
    show: Arm,
    control: Arm,
    cost_change: &'static str,
    rework_change: &'static str,
    result: &'static str,
}

#[derive(Debug, Serialize)]
struct Arm {
    sessions: u64,
    passed: u64,
    followed: u64,
}

fn count(n: u64) -> u64 {
    n.min(MAX_COUNT)
}

fn arm(numbers: &ArmNumbers) -> Arm {
    Arm {
        sessions: count(numbers.sessions),
        passed: count(numbers.passed),
        followed: count(numbers.followed),
    }
}

impl Savers {
    /// The part of the payload for `facts`.
    pub(super) fn of(facts: &SaverFacts) -> Self {
        let ab = facts.ab.map(|ab| Ab {
            show: arm(&ab.show),
            control: arm(&ab.control),
            cost_change: cost_change(raw_cost_change(&ab.show, &ab.control)),
            rework_change: rework_change(raw_rework_change(&ab.show, &ab.control)),
            result: ab.result.name(),
        });
        Self {
            notices: Notices {
                big: count(facts.notices.big),
                cold: count(facts.notices.cold),
                followed_by_reset: count(facts.notices.followed_by_reset),
            },
            effort: Effort {
                mode: facts.mode.name(),
                advised: count(facts.effort.advised),
                untested: count(facts.effort.untested),
                no_advice: count(facts.effort.no_advice),
                ab,
            },
        }
    }
}
