//! The log formats of the agents, and what is different between them.

use std::path::{Path, PathBuf};

use clap::ValueEnum;

use super::codex::CodexFile;
use super::command_code::{self, CommandCodeFile};
use super::copilot::{self, CopilotFile};
use super::dsh::{self, DshFile};
use super::locations::default_dirs_of;
use super::opencode;
use super::parse::{BadLine, Entry, parse_line};

/// A session log format that the meter reads. This is the `meter` ability of an agent.
/// [`crate::setup`] is the `connect` ability.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    /// The logs of Claude Code.
    #[default]
    ClaudeCode,
    /// The logs of the OpenAI Codex CLI.
    Codex,
    /// The database of OpenCode.
    #[value(name = "opencode")]
    OpenCode,
    /// The logs of DeepSeek Harness.
    #[value(name = "deepseek-harness", alias = "dsh")]
    DeepSeekHarness,
    /// The logs of Command Code.
    CommandCode,
    /// The logs of the GitHub Copilot CLI. NOTE: built from public format descriptions, not
    /// checked on real logs.
    #[value(name = "copilot-cli")]
    CopilotCli,
}

impl LogFormat {
    /// The log locations that the meter reads if the user gives none: directories, or for
    /// OpenCode the database file.
    pub fn default_dirs(self) -> Vec<PathBuf> {
        default_dirs_of(self)
    }

    /// The name of the agent on the command line. The saved hours use it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::DeepSeekHarness => "deepseek-harness",
            Self::CommandCode => "command-code",
            Self::CopilotCli => "copilot-cli",
        }
    }

    /// The log location in the directory that the user gives.
    pub fn location_in(self, dir: PathBuf) -> PathBuf {
        match self {
            Self::OpenCode => dir.join(opencode::DATABASE),
            _ => dir,
        }
    }

    /// The environment variable that moves the log location, if one exists.
    pub fn dir_variable(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("CLAUDE_CONFIG_DIR"),
            Self::Codex => Some("CODEX_HOME"),
            Self::OpenCode => Some("OPENCODE_DB"),
            Self::DeepSeekHarness => Some("DSH_HOME"),
            Self::CommandCode => None,
            Self::CopilotCli => Some("COPILOT_HOME"),
        }
    }

    /// True if a file with this name is a session log.
    pub(super) fn is_log(self, name: &[u8]) -> bool {
        match self {
            Self::ClaudeCode | Self::Codex => name.ends_with(b".jsonl"),
            Self::CommandCode => command_code::is_log(name),
            Self::DeepSeekHarness => dsh::version(name).is_some(),
            Self::CopilotCli => copilot::is_log(name),
            Self::OpenCode => false,
        }
    }

    /// The files that the meter reads, of all session logs.
    pub(super) fn select(self, files: Vec<PathBuf>) -> Vec<PathBuf> {
        match self {
            Self::DeepSeekHarness => dsh::newest(files),
            Self::CopilotCli => copilot::session_logs(files),
            _ => files,
        }
    }

    /// True if the meter must decompress the file.
    pub(super) fn is_compressed(self, path: &Path) -> bool {
        self == Self::DeepSeekHarness && path.extension().is_some_and(|e| e == "zstd")
    }

    /// A parser for the lines of one file. With `trace`, a Claude Code entry has the events of
    /// the cost breakdown.
    pub(super) fn parser(self, trace: bool) -> FileParser {
        match self {
            Self::ClaudeCode => FileParser::ClaudeCode { trace },
            Self::Codex => FileParser::Codex(CodexFile::default()),
            Self::CommandCode => FileParser::CommandCode(CommandCodeFile::default()),
            Self::DeepSeekHarness => FileParser::DeepSeekHarness(DshFile::default()),
            Self::CopilotCli => FileParser::CopilotCli(CopilotFile::default()),
            Self::OpenCode => FileParser::NoLines,
        }
    }

    /// The `count` characters of a session id that the report shows.
    pub(super) fn short_session(self, id: &str, count: usize) -> String {
        let skip = match self {
            Self::ClaudeCode => 0,
            // An id can start with the time or a fixed word. Its end tells sessions apart.
            _ => id.chars().count().saturating_sub(count),
        };
        id.chars().skip(skip).take(count).collect()
    }

    /// The name of each token type, in the order of the token counts. `None`: no such type.
    pub(super) fn token_types(self) -> [Option<&'static str>; 5] {
        let names = match self {
            Self::ClaudeCode | Self::CommandCode => [
                "new input",
                "5 min write",
                "1 h write",
                "cache read",
                "output",
            ],
            Self::Codex | Self::OpenCode | Self::DeepSeekHarness | Self::CopilotCli => {
                ["new input", "cache write", "", "cache read", "output"]
            }
        };
        names.map(|name| Some(name).filter(|n| !n.is_empty()))
    }

    /// The note of the report.
    pub(super) fn note(self) -> &'static str {
        match self {
            Self::ClaudeCode | Self::DeepSeekHarness => {
                "Costs are list price estimates. Token counts of tool results are estimates."
            }
            Self::Codex => {
                "Costs are API list price estimates, also for a ChatGPT plan. Cache writes use \
                 the 30 minute price. Token counts of tool results are estimates. The Codex logs \
                 do not record a failed tool call."
            }
            Self::OpenCode => {
                "Costs are list price estimates, or the cost that OpenCode recorded. Token \
                 counts of tool results are estimates. Title requests and removed (reverted) \
                 messages are not in the report."
            }
            Self::CommandCode => {
                "Costs are list price estimates, or the cost that Command Code recorded. Token \
                 counts of tool results are estimates. The logs mark no subagent and no failed \
                 tool call. A request with no reply in the log can be missing, for example a \
                 title or compaction request."
            }
            Self::CopilotCli => {
                "Costs are API list price estimates, also for a Copilot plan. Token counts of tool \
                 results are estimates. A session with no usage record counts the totals of its \
                 shutdown events, one request for each model and shutdown. The reader comes from \
                 public format descriptions and is not checked on real logs."
            }
        }
    }

    /// True if the logs record that a tool call failed.
    pub(super) fn records_tool_failures(self) -> bool {
        !matches!(self, Self::Codex | Self::CommandCode)
    }

    /// True if a later line of a request is a copy, for example in a forked session. Claude
    /// Code writes one request on more than one line, and the largest one counts.
    pub(super) fn first_copy_wins(self) -> bool {
        self != Self::ClaudeCode
    }

    /// True if the logs give the events of the cost breakdown.
    pub(super) fn has_breakdown(self) -> bool {
        self == Self::ClaudeCode
    }

    /// True if the agent can compress old logs that the meter does not read.
    pub(super) fn compresses_logs(self) -> bool {
        self == Self::Codex
    }
}

/// Reads the lines of one file. Some formats keep state from line to line.
#[derive(Debug)]
pub(super) enum FileParser {
    ClaudeCode {
        trace: bool,
    },
    Codex(CodexFile),
    CommandCode(CommandCodeFile),
    DeepSeekHarness(DshFile),
    CopilotCli(CopilotFile),
    /// The source is a database, not lines.
    NoLines,
}

impl FileParser {
    /// Reads one line. `None` is a line that the meter does not count.
    pub(super) fn parse_line(&mut self, line: &[u8]) -> Result<Option<Entry>, BadLine> {
        match self {
            Self::ClaudeCode { trace } => parse_line(line, *trace),
            Self::Codex(file) => file.parse_line(line),
            Self::CommandCode(file) => file.parse_line(line),
            Self::DeepSeekHarness(file) => file.parse_line(line),
            Self::CopilotCli(file) => file.parse_line(line),
            Self::NoLines => Ok(None),
        }
    }

    /// The next entry that the parser kept back, for example a request that waited for its model.
    pub(super) fn take_queued(&mut self) -> Option<Entry> {
        match self {
            Self::CopilotCli(file) => file.take_queued(),
            _ => None,
        }
    }

    /// Ends the file. The parser then gives the entries that it kept back.
    pub(super) fn end_file(&mut self) {
        if let Self::CopilotCli(file) = self {
            file.end_file();
        }
    }
}
