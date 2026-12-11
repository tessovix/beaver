//! The local part of the usage report: the payload, the switch, and the question.
//!
//! The sender (`send`) opens a connection only if `ENDPOINT` is set. It is set to the report Worker.
//! The payload holds counts, ranges, and fixed names only. It holds no id, no path, no project,
//! no text of a prompt or of a reply, and no name that the user chose.

mod ask;
mod bucket;
mod collect;
mod payload;
mod savers;
mod send;
mod switch;
mod view;
mod week;

#[cfg(test)]
mod savers_tests;
#[cfg(test)]
mod tests;

pub use ask::ask_if_due;
pub use collect::{Inputs, collect};
pub use payload::Payload;
pub use send::{HttpTransport, Plan, body, prepare, send_due};
pub use switch::{
    Answer, QUESTION_VERSION, Reason, TelemetrySettings, effective_enabled, env_keeps_off, reason,
};

/// The server that receives the report. With `None`, nothing is sent and no request is built.
pub(crate) const ENDPOINT: Option<&str> = Some("https://beaver-report.tessovix.com/v1/report");

/// The line that `beaver telemetry show` prints under the payload.
pub fn send_note() -> &'static str {
    match ENDPOINT {
        None => "Nothing is sent: no server is set.",
        Some(_) => "The next report goes to beaver-report.tessovix.com, only after you answer yes.",
    }
}

/// One sentence that tells what the report holds.
pub const SUMMARY: &str = "Beaver can share anonymous usage numbers: counts and ranges of \
     requests, tokens, built-in tools, and Beaver savers, with no prompt, no path, no id, and no \
     name that you chose.";
