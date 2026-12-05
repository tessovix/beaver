//! The local part of the usage report: the payload, the switch, and the question.
//!
//! This module never opens a network connection. It has no sender, no timer, and no HTTP client.
//! The payload holds counts, ranges, and fixed names only. It holds no id, no path, no project,
//! no text of a prompt or of a reply, and no name that the user chose.

mod ask;
mod bucket;
mod collect;
mod payload;
mod switch;
mod view;
mod week;

#[cfg(test)]
mod tests;

pub use ask::ask_if_due;
pub use collect::{Inputs, collect};
pub use payload::Payload;
pub use switch::{
    Answer, QUESTION_VERSION, Reason, TelemetrySettings, effective_enabled, env_keeps_off, reason,
};

/// The server that receives the report. No server is chosen yet (owner decision pending). With
/// `None`, nothing is sent.
const ENDPOINT: Option<&str> = None;

/// The line that `beaver telemetry show` prints under the payload.
pub fn send_note() -> &'static str {
    match ENDPOINT {
        None => "Nothing is sent: no server is set.",
        Some(_) => "The next report goes to the server that is set.",
    }
}

/// One sentence that tells what the report holds.
pub const SUMMARY: &str = "Beaver can share anonymous usage numbers: counts and ranges of \
     requests, tokens, and built-in tools, with no prompt, no path, no id, and no name that you \
     chose.";
