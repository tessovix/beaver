//! Savers: rules that can lower the cost of a coding agent.
//!
//! The effort saver can advise a lower reasoning effort. It runs in shadow mode only: Beaver shows
//! no advice, and keeps a record of the advice that it would give. The files hold salted hashes,
//! effort levels, counts, costs, and times. They hold no path, no session id, and no prompt text.

mod config;
mod effort;
mod files;
mod summary;

#[cfg(test)]
mod tests;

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
