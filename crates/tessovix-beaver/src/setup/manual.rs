//! An agent file that Beaver in a container cannot edit: the user changes it on the host.

use std::path::{Path, PathBuf};

use super::{Agent, Env};

#[cfg(test)]
mod tests;

/// Note about the sign-in of Claude Code.
pub(super) const CLAUDE_NOTE: &str = "Claude Code also needs ANTHROPIC_API_KEY or apiKeyHelper.";

/// Beaver runs in a container, and the user did not mount the directory of the file. The message
/// tells the user what to change on the host.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Unmanaged(String);

impl Unmanaged {
    /// The message for the file at `path`. `value` is the value of the Beaver key.
    pub(super) fn new(agent: Agent, path: &Path, value: &str, remove: bool) -> Self {
        let line = match agent {
            Agent::ClaudeCode => format!("\"env\": {{\"ANTHROPIC_BASE_URL\": \"{value}\"}}"),
            Agent::Codex => format!("openai_base_url = \"{value}\""),
            Agent::Opencode => format!(
                "\"providers\": {{\"anthropic\": {{\"settings\": {{\"baseURL\": \"{value}\"}}}}}}"
            ),
        };
        let place = match agent {
            Agent::Codex => " (before the first table)",
            Agent::ClaudeCode | Agent::Opencode => "",
        };
        let action = if remove {
            "remove this from"
        } else {
            "add this to"
        };
        let mut message = format!(
            "Beaver in a container cannot change {path}, because its directory is not mounted. \
             On the host, {action} the file{place}:\n  {line}",
            path = path.display()
        );
        if agent == Agent::ClaudeCode && !remove {
            message.push('\n');
            message.push_str(CLAUDE_NOTE);
        }
        Self(message)
    }
}

/// `path` with `~` in place of the home directory, because the host has a different one. The
/// short form has `/` between its parts on each system.
pub(super) fn from_home(path: &Path, env: Env) -> PathBuf {
    env("HOME")
        .and_then(|home| path.strip_prefix(home).ok())
        .map_or_else(
            || path.to_path_buf(),
            |rest| {
                let parts: Vec<_> = rest.iter().map(|part| part.to_string_lossy()).collect();
                PathBuf::from(format!("~/{}", parts.join("/")))
            },
        )
}
