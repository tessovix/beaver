//! The main request of one Claude Code log line, for the context notice.

use super::parse::{Body, parse_line};
use super::tasks::effort::Effort;

/// A request of the main chat of Claude Code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainRequest {
    /// The time of the line, in Unix milliseconds.
    pub ts_ms: u64,
    /// The model name.
    pub model: String,
    /// New input, cache read, and cache write tokens.
    pub prompt_tokens: u64,
    /// The reasoning effort of the line. `None`: no known level.
    pub effort: Option<Effort>,
}

/// The main request of one JSONL line. `None` if the line has no usage, comes from a subagent, or
/// is not valid. It uses the parser of the meter.
pub fn main_request(line: &[u8]) -> Option<MainRequest> {
    let entry = parse_line(line, false).ok()??;
    let Body::Assistant {
        request: Some((_, request)),
        ..
    } = entry.body
    else {
        return None;
    };
    (!request.subagent).then(|| MainRequest {
        ts_ms: entry.ts_ms,
        model: request.model,
        prompt_tokens: request.tokens.prompt(),
        effort: request.effort,
    })
}
