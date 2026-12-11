//! Savers: rules that can lower the cost of a coding agent.
//!
//! The effort saver can advise a lower reasoning effort. In shadow mode Beaver shows no advice, and
//! keeps a record of the advice that it would give. In ab mode half of the sessions also see one
//! advice line, so that the breakdown can compare the cost of both halves. The files hold salted hashes,
//! effort levels, counts, costs, and times. They hold no path, no session id, and no prompt text.

mod ab;
mod ab_result;
mod config;
mod effort;
mod files;
mod summary;

#[cfg(test)]
mod ab_result_tests;
#[cfg(test)]
mod ab_tests;
#[cfg(test)]
mod tests;

pub use ab::{Arm, PLAN_TEXT, advice_line, arm_of};
pub use ab_result::{
    AB_MAX_COST_SHARE, AB_MAX_DAYS, AB_MAX_REWORK_RISE, AB_MIN_PASSED, AbResult, ArmNumbers,
    ab_result, cost_change, rework_change,
};
pub use config::{EffortMode, ModeError, SaverSettings};
pub use effort::{
    Advice, EffortStats, LevelStats, MAX_REWORK_RISE, MAX_STATS_AGE_MS, MIN_ADVISED_TASKS,
    MIN_COST_RATIO, MIN_CURRENT_TASKS, NoAdvice, RepoStats, ShadowEvent, advise, advised_for,
};
pub use files::{
    MAX_REPOS, MAX_SHADOW_BYTES, MAX_SHADOW_LINES, append_shadow, load_stats, read_shadow,
    save_stats, shadow_path, stats_path,
};
pub use summary::{ShadowSummary, summarize_shadow};
