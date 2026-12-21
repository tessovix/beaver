//! `beaver meter`: where the tokens and the money go in the local session logs of a coding agent.
//!
//! The output holds counts and names only. It holds no prompt text, no tool input or result
//! text, no file path from the logs, and no working directory. The meter does not use the network.

mod breakdown;
mod carry;
mod codex;
mod collect;
mod command_code;
mod compare;
mod copilot;
mod dsh;
mod files;
mod format;
mod frames;
mod gaps;
mod heatmap;
mod history;
mod hours;
mod line;
mod locations;
mod nudges;
mod opencode;
mod parse;
mod quota;
mod render;
mod route_shadow;
mod rows;
mod shadow;
mod source;
mod startup;
mod summary;
mod tasks;
pub(crate) mod time;
mod trace;

#[cfg(test)]
mod hook_denied_tests;
#[cfg(test)]
mod summary_tests;
#[cfg(test)]
mod tests;

pub use breakdown::{
    Breakdown, breakdown, to_json as breakdown_to_json, to_text as breakdown_to_text,
};
pub use collect::{Filter, Records};
pub use compare::{Compare, CompareError, to_json as compare_to_json, to_text as compare_to_text};
pub use files::scan;
pub use format::LogFormat;
pub use history::history_path;
pub use line::{CacheTtl, MainRequest, main_request};
pub use locations::default_dirs;
pub use render::{to_json, to_text};
pub use rows::Summary;
pub use source::{Source, save_history};
pub use startup::{beaver_plugin_enabled, configured_server_count, enabled_plugin_count, home_dir};
pub use summary::summarize;
pub use tasks::effort::Effort;
