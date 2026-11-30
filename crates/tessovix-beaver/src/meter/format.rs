//! The log formats of the agents, and what is different between them.

use std::path::PathBuf;

use super::codex::CodexFile;
use super::files::default_dirs_of;
use super::parse::{BadLine, Entry, parse_line};
use crate::setup::Agent;

/// A session log format that the meter reads. This is the `meter` ability of an agent.
/// [`crate::setup`] is the `connect` ability.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// The logs of Claude Code.
    #[default]
    ClaudeCode,
    /// The logs of the OpenAI Codex CLI.
    Codex,
}

impl LogFormat {
    /// The log format of `agent`. `None`: the meter cannot read its logs.
    pub fn of(agent: Agent) -> Option<Self> {
        match agent {
            Agent::ClaudeCode => Some(Self::ClaudeCode),
            Agent::Codex => Some(Self::Codex),
            Agent::Opencode => None,
        }
    }

    /// The log directories that the meter reads if the user gives none.
    pub fn default_dirs(self) -> Vec<PathBuf> {
        default_dirs_of(self)
    }

    /// The environment variable that moves the log directories.
    pub fn dir_variable(self) -> &'static str {
        match self {
            Self::ClaudeCode => "CLAUDE_CONFIG_DIR",
            Self::Codex => "CODEX_HOME",
        }
    }

    /// A parser for the lines of one file.
    pub(super) fn parser(self) -> FileParser {
        match self {
            Self::ClaudeCode => FileParser::ClaudeCode,
            Self::Codex => FileParser::Codex(CodexFile::default()),
        }
    }

    /// The `count` characters of a session id that the report shows.
    pub(super) fn short_session(self, id: &str, count: usize) -> String {
        let skip = match self {
            Self::ClaudeCode => 0,
            // A Codex id starts with the time (UUID version 7). Its end tells sessions apart.
            Self::Codex => id.chars().count().saturating_sub(count),
        };
        id.chars().skip(skip).take(count).collect()
    }

    /// The name of each token type, in the order of the token counts. `None`: no such type.
    pub(super) fn token_types(self) -> [Option<&'static str>; 5] {
        let names = match self {
            Self::ClaudeCode => [
                "new input",
                "5 min write",
                "1 h write",
                "cache read",
                "output",
            ],
            Self::Codex => ["new input", "cache write", "", "cache read", "output"],
        };
        names.map(|name| Some(name).filter(|n| !n.is_empty()))
    }

    /// The note of the report.
    pub(super) fn note(self) -> &'static str {
        match self {
            Self::ClaudeCode => {
                "Costs are list price estimates. Token counts of tool results are estimates."
            }
            Self::Codex => {
                "Costs are API list price estimates, also for a ChatGPT plan. Cache writes use \
                 the 30 minute price. Token counts of tool results are estimates. The Codex logs \
                 do not record a failed tool call."
            }
        }
    }

    /// True if the logs record that a tool call failed.
    pub(super) fn records_tool_failures(self) -> bool {
        self == Self::ClaudeCode
    }

    /// True if the agent can compress old logs. The meter does not read those.
    pub(super) fn compresses_logs(self) -> bool {
        self == Self::Codex
    }
}

/// Reads the lines of one file. Some formats keep state from line to line.
#[derive(Debug)]
pub(super) enum FileParser {
    ClaudeCode,
    Codex(CodexFile),
}

impl FileParser {
    /// Reads one line. `None` is a line that the meter does not count.
    pub(super) fn parse_line(&mut self, line: &[u8]) -> Result<Option<Entry>, BadLine> {
        match self {
            Self::ClaudeCode => parse_line(line),
            Self::Codex(file) => file.parse_line(line),
        }
    }
}
