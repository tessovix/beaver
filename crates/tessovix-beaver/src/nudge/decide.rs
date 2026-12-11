//! The pure decision: which notice, if any, the user sees before this turn.
//!
//! - Notice `Big`: the prompt has the threshold tokens or more. It shows once for each session.
//!   It shows again only after a reset (the prompt is below 50% of the level of the last notice).
//! - Notice `Cold`: the last reply is older than the cache lifetime and the prompt has 100 000
//!   tokens or more. The lifetime is 1 hour if the last cache write was a 1 hour write, else 5
//!   minutes. It shows once for each pause, keyed by the time of the last reply.
//! - `Cold` wins over `Big`. The user never sees both in one turn.

use serde::{Deserialize, Serialize};

use super::config::Config;
use crate::meter::CacheTtl;
use crate::price::Price;

const COLD_MIN_TOKENS: u64 = 100_000;
/// The size from which `idleCompaction` of Claude Code compacts an idle chat on its own.
const IDLE_COMPACT_TOKENS: u64 = 200_000;
const ROUND_TOKENS: u64 = 10_000;
const MINUTE_MS: u64 = 60_000;

/// The last main reply of the transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The time of the reply line, in Unix milliseconds.
    pub ts_ms: u64,
    /// New input, cache read, and cache write tokens of the reply.
    pub prompt_tokens: u64,
    /// The price row of the model of the reply, if the table has one.
    pub price: Option<Price>,
    /// The lifetime of the cache of the session.
    pub cache_ttl: CacheTtl,
}

/// What the hook remembers of one session. A value of 0 means none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    /// The prompt tokens at the last notice. 0 after a reset.
    #[serde(default)]
    pub tokens: u64,
    /// The time of the last notice.
    #[serde(default)]
    pub notice_ms: u64,
    /// The time of the last reply of the pause that had a `Cold` notice.
    #[serde(default)]
    pub pause_key: u64,
    /// The last change of this entry. The cap of the state file uses it.
    #[serde(default)]
    pub updated_ms: u64,
    /// True if the session has seen the advice line of the effort A/B test.
    #[serde(default)]
    pub effort_shown: bool,
}

/// The kind of a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The context is big.
    Big,
    /// The cache is cold.
    Cold,
}

/// A notice for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The kind.
    pub kind: Kind,
    /// The text.
    pub text: String,
}

/// The notice for this turn. `now_ms` is the time now, in Unix milliseconds.
pub fn decide(
    snapshot: &Snapshot,
    state: &SessionState,
    config: &Config,
    now_ms: u64,
) -> Option<Notice> {
    if !config.enabled {
        return None;
    }
    let tokens = snapshot.prompt_tokens;
    let pause_ms = now_ms.saturating_sub(snapshot.ts_ms);
    if pause_ms > snapshot.cache_ttl.ms()
        && tokens >= COLD_MIN_TOKENS
        && state.pause_key != snapshot.ts_ms
    {
        return Some(Notice {
            kind: Kind::Cold,
            text: cold_text(snapshot, pause_ms),
        });
    }
    if tokens >= config.threshold && is_new_level(state.tokens, tokens) {
        return Some(Notice {
            kind: Kind::Big,
            text: format!(
                "Beaver: this chat holds about {}k tokens, and each reply reads all of them \
                 again. For a new topic, run /clear. For the same topic, run /compact. To let Claude \
                 Code compact on its own at that size, run /autocompact 200k, or set \
                 autoCompactWindow to 200000 in the Claude Code settings.",
                thousands(tokens)
            ),
        });
    }
    None
}

/// True if the user did not see a `Big` notice at this level.
fn is_new_level(last: u64, tokens: u64) -> bool {
    last == 0 || is_reset(last, tokens)
}

fn is_reset(last: u64, tokens: u64) -> bool {
    tokens.saturating_mul(2) < last
}

/// The state after this turn. A reset clears the level, so a later growth can show a notice.
pub fn next_state(
    snapshot: &Snapshot,
    state: &SessionState,
    notice: Option<&Notice>,
    now_ms: u64,
) -> SessionState {
    let tokens = snapshot.prompt_tokens;
    match notice {
        Some(notice) => SessionState {
            tokens,
            notice_ms: now_ms,
            pause_key: if notice.kind == Kind::Cold {
                snapshot.ts_ms
            } else {
                state.pause_key
            },
            updated_ms: now_ms,
            ..*state
        },
        None if state.tokens > 0 && is_reset(state.tokens, tokens) => SessionState {
            tokens: 0,
            updated_ms: now_ms,
            ..*state
        },
        None => *state,
    }
}

fn cold_text(snapshot: &Snapshot, pause_ms: u64) -> String {
    let tokens = snapshot.prompt_tokens;
    let cost = snapshot
        .price
        .map(|p| tokens as f64 * (snapshot.cache_ttl.write_price(&p) - p.cache_read) / 1_000_000.0)
        .filter(|usd| usd.is_finite() && *usd >= 0.0)
        .map_or_else(String::new, |usd| format!(" (about ${usd:.2})"));
    format!(
        "Beaver: you paused {} minutes, so the cache is cold. This prompt rewrites about {}k \
         tokens{cost}. Before a long break or at a usage limit, run /compact while the cache is \
         warm. For a new topic, run /clear.{}",
        pause_ms / MINUTE_MS,
        thousands(tokens),
        idle_compaction_hint(snapshot.cache_ttl, tokens)
    )
}

/// The sentence about the idle compaction of Claude Code. It applies only to the 1 hour cache.
fn idle_compaction_hint(cache_ttl: CacheTtl, tokens: u64) -> &'static str {
    match (cache_ttl, tokens < IDLE_COMPACT_TOKENS) {
        (CacheTtl::FiveMinutes, _) => "",
        (CacheTtl::OneHour, true) => {
            " To let Claude Code compact idle chats of this size on its own, set \
             CLAUDE_CODE_IDLE_COMPACT_MIN_TOKENS=100000."
        }
        (CacheTtl::OneHour, false) => {
            " Claude Code's idleCompaction setting compacts such chats before the cache \
             expires; check that it is on."
        }
    }
}

/// Tokens to the nearest 10 000, in thousands.
fn thousands(tokens: u64) -> u64 {
    round_tokens(tokens) / 1000
}

/// Tokens to the nearest 10 000.
pub(super) fn round_tokens(tokens: u64) -> u64 {
    tokens.saturating_add(ROUND_TOKENS / 2) / ROUND_TOKENS * ROUND_TOKENS
}

/// The one JSON object that the hook prints. Only the user sees `systemMessage`.
pub fn output(notice: &Notice) -> String {
    output_lines(&[notice.text.as_str()])
}

/// The one JSON object for one or more lines. The lines go in one `systemMessage`, one on each line.
pub fn output_lines(lines: &[&str]) -> String {
    serde_json::json!({ "systemMessage": lines.join("\n") }).to_string()
}
