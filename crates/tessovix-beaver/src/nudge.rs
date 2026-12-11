//! The context notice: a hook of Claude Code that tells the user, before a costly turn, to run
//! `/clear` or `/compact`.
//!
//! The hook only shows a short notice to the user. It never changes a file of the user, never
//! blocks, and never reads or keeps the text of the prompt. It reads the token counts of the last
//! lines of the transcript of the user. It keeps a salted hash of the session id, token counts,
//! and times in the data directory. A failure of any step gives no output.
//!
//! The same run feeds the effort saver in shadow mode (see [`crate::saver`]). It reads the effort
//! level of the last lines and writes one record. It shows nothing.

mod config;
mod decide;
mod input;
mod refresh;
mod run;
mod shadow;
mod store;
mod tail;

#[cfg(test)]
mod ab_tests;
#[cfg(test)]
mod refresh_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod shadow_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ttl_tests;

pub use config::{
    Config, DEFAULT_THRESHOLD, NUDGE_VAR, NudgeSettings, Why, config_of, enabled_by, enabled_why,
};
pub use decide::{Kind, Notice, SessionState, Snapshot, decide, next_state, output, output_lines};
pub use refresh::spawn_refresh;
pub use run::{Host, run};
pub use store::{Event, events_path, read_events};
