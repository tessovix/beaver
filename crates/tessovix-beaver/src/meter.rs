//! `beaver meter`: where the tokens and the money go in the local session logs of a coding agent.
//!
//! The output holds counts and names only. It holds no prompt text, no tool input or result
//! text, no file path from the logs, and no working directory. The meter does not use the network.

mod codex;
mod collect;
mod files;
mod format;
mod parse;
mod quota;
mod render;
mod rows;
mod source;
mod summary;
mod time;

#[cfg(test)]
mod summary_tests;
#[cfg(test)]
mod tests;

pub use collect::{Filter, Records};
pub use files::{default_dirs, scan};
pub use format::LogFormat;
pub use render::{to_json, to_text};
pub use rows::Summary;
pub use source::Source;
pub use summary::summarize;
