//! Request profile: feature extraction (pure), the JSONL row, and the single writer thread.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Auxiliary calls have no tools and at most this many output tokens allowed.
const AUX_MAX_TOKENS: u64 = 4096;
/// Without `max_tokens`, a request this short is treated as auxiliary.
const AUX_MAX_MESSAGES: u64 = 2;
/// Characters of system + first user text used for the fallback session key.
const SESSION_TEXT_CHARS: usize = 2000;
/// Bound on the "seen sessions" set before it is cleared.
const SEEN_CAP: usize = 10_000;
/// Rows buffered between handlers and the writer.
pub const QUEUE_CAP: usize = 1024;

/// Wire API of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Api {
    AnthropicMessages,
    OpenaiResponses,
    OpenaiChat,
}

/// Auxiliary (title, summary, ...) vs main agent-loop call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallType {
    Auxiliary,
    Main,
}

/// One profile row. Contains no prompt/response content, header values or raw paths.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Row {
    pub ts: u64,
    pub api: Api,
    pub agent: String,
    pub model: String,
    pub stream: bool,
    pub est_input_tokens: u64,
    pub system_chars: u64,
    pub message_count: u64,
    pub user_turns: u64,
    pub tool_count: u64,
    pub tool_result_count: u64,
    pub has_image: bool,
    pub max_tokens: Option<u64>,
    pub call_type: CallType,
    pub project: Option<String>,
    pub session: String,
    pub turn_index: u64,
    pub first_in_session: bool,
    pub status: u16,
    pub error: Option<String>,
    pub ttft_ms: Option<u64>,
    pub duration_ms: u64,
    pub aborted: bool,
    pub input_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub route: String,
    pub route_reason: String,
    /// Cost with all prompt tokens at the input price. It can be above the cost: a cache write
    /// costs more than the input price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncached_cost_usd: Option<f64>,
    /// Cost at the list price of Claude or GPT, for a request to a provider with its own price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_cost_usd: Option<f64>,
    /// Script of the newest user text. The row has the class only, no text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<Script>,
    /// Characters that the script class counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_chars: Option<u64>,
}

/// Request features computed from the body alone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Features {
    pub model: String,
    pub stream: bool,
    pub est_input_tokens: u64,
    pub system_chars: u64,
    pub message_count: u64,
    pub user_turns: u64,
    pub tool_count: u64,
    pub tool_result_count: u64,
    pub has_image: bool,
    pub max_tokens: Option<u64>,
    /// Directory named by a "Working directory:" line in the system prompt.
    pub working_dir: Option<String>,
    /// Anthropic `metadata.user_id`.
    pub metadata_user_id: Option<String>,
    /// Script class and character count of the newest user text. `None`: no text.
    pub script: Option<(Script, u64)>,
    system_text: String,
    first_user_text: String,
}

/// Single place for the auxiliary/main rule.
pub fn call_type(tool_count: u64, max_tokens: Option<u64>, message_count: u64) -> CallType {
    let short = match max_tokens {
        Some(m) => m <= AUX_MAX_TOKENS,
        None => message_count <= AUX_MAX_MESSAGES,
    };
    if tool_count == 0 && short {
        CallType::Auxiliary
    } else {
        CallType::Main
    }
}

/// Agent name from the `user-agent` header.
pub fn agent_from_ua(ua: &str) -> &'static str {
    let ua = ua.to_ascii_lowercase();
    if ua.contains("opencode") {
        "opencode"
    } else if ua.contains("claude") {
        "claude-code"
    } else if ua.contains("codex") {
        "codex"
    } else {
        "other"
    }
}

/// Nearest ancestor of `dir` (or `dir` itself) for which `has_git` holds, else `dir`.
pub fn project_root(dir: &Path, has_git: impl Fn(&Path) -> bool) -> PathBuf {
    dir.ancestors()
        .find(|p| has_git(p))
        .unwrap_or(dir)
        .to_path_buf()
}

/// Hex SHA-256 of `salt` + `\0` + `s`.
pub fn salted_hash(salt: &str, s: &str) -> String {
    let mut h = Sha256::new();
    h.update(salt.as_bytes());
    h.update([0]);
    h.update(s.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Features {
    /// Salted hash of the git root of the working directory, if one was announced.
    pub fn project(&self, salt: &str) -> Option<String> {
        let dir = PathBuf::from(self.working_dir.as_deref()?);
        let root = project_root(&dir, |p| p.join(".git").exists());
        Some(salted_hash(salt, &root.to_string_lossy()))
    }

    /// Salted session hash: metadata user id, else `header_session`, else system + first user text.
    pub fn session(&self, salt: &str, header_session: Option<&str>) -> String {
        let key = match (&self.metadata_user_id, header_session) {
            (Some(id), _) => id.clone(),
            (None, Some(h)) => h.to_owned(),
            (None, None) => format!("{}\n{}", self.system_text, self.first_user_text)
                .chars()
                .take(SESSION_TEXT_CHARS)
                .collect(),
        };
        salted_hash(salt, &key)
    }

    /// Auxiliary or main, per [`call_type`].
    pub fn call_type(&self) -> CallType {
        call_type(self.tool_count, self.max_tokens, self.message_count)
    }
}

mod extract;
mod script;
mod writer;

pub use extract::extract;
pub use script::{SCAN_CAP, Scan, Script};
pub use writer::spawn_writer;

#[cfg(test)]
mod tests;
