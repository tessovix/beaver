//! The command line of `beaver`: the arguments, the commands, and their options.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use tessovix_beaver::meter;
use tessovix_beaver::ports::MIN_PORT;
use tessovix_beaver::setup::Agent;

#[derive(Parser)]
#[command(
    name = "beaver",
    version,
    about = "Token meter and local proxy for coding agents",
    long_about = "Token meter and local proxy for coding agents. With no command, Beaver runs \
        the proxy and the web page, and opens the browser.",
    args_conflicts_with_subcommands = true
)]
pub(crate) struct Cli {
    /// Do not open the browser.
    #[arg(long)]
    pub(crate) no_open: bool,
    /// Port of the proxy (default: BEAVER_PORT, else the settings, else 4000).
    #[arg(long, value_name = "N", value_parser = port_parser())]
    pub(crate) port: Option<u16>,
    /// Port of the web page (default: BEAVER_UI_PORT, else the settings, else 4001).
    #[arg(long, value_name = "N", value_parser = port_parser())]
    pub(crate) ui_port: Option<u16>,
    #[command(subcommand)]
    pub(crate) cmd: Option<Cmd>,
}

#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// Run the passthrough proxy.
    Serve {
        /// Address and port of the proxy (default: 127.0.0.1, or 0.0.0.0 in a container, with
        /// the port of BEAVER_PORT or of the settings).
        #[arg(long)]
        listen: Option<String>,
        /// Profile JSONL path (default: <data dir>/profile.jsonl).
        #[arg(long)]
        profile: Option<PathBuf>,
        /// Address of your own engine (for example llama-server), such as http://127.0.0.1:8081.
        #[arg(long, env = "BEAVER_LOCAL_URL", requires = "local_model")]
        local_url: Option<String>,
        /// A request for this model name goes to your engine, without your provider key.
        #[arg(long, env = "BEAVER_LOCAL_MODEL", requires = "local_url")]
        local_model: Option<String>,
    },
    /// Print statistics from the request profile of the proxy and from delegation.
    Report {
        #[arg(long)]
        profile: Option<PathBuf>,
        /// Context size (tokens) a local model could handle.
        #[arg(long, default_value_t = 32_000)]
        max_context: u64,
    },
    /// Show where the tokens and the money go in the local logs of a coding agent.
    Meter {
        /// The agent whose logs Beaver reads.
        #[arg(long, value_enum, default_value_t = meter::LogFormat::ClaudeCode)]
        agent: meter::LogFormat,
        /// Count only the last N days.
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..))]
        days: u32,
        /// Count only lines whose working directory contains TEXT.
        #[arg(long, value_name = "TEXT")]
        project: Option<String>,
        /// Read these log directories (default: the log directories of the agent). For
        /// opencode, the directory that holds opencode.db. Can be given more than once.
        #[arg(long)]
        dir: Vec<PathBuf>,
        /// Print the cost breakdown: large and repeated reads, images, failure loops, turns, and
        /// compaction.
        #[arg(long)]
        breakdown: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        #[command(subcommand)]
        action: Option<MeterAction>,
    },
    /// Open the local web page without the proxy.
    Ui {
        /// Loopback address and port of the page (default: 127.0.0.1, or 0.0.0.0 in a
        /// container, with the port of BEAVER_UI_PORT or of the settings).
        #[arg(long)]
        listen: Option<String>,
        /// Do not open the browser.
        #[arg(long)]
        no_open: bool,
    },
    /// Point a coding agent at the Beaver proxy.
    Setup {
        agent: Agent,
        /// Undo the change.
        #[arg(long)]
        remove: bool,
        /// Proxy URL that the agent uses (default: 127.0.0.1, with the port of BEAVER_PORT or
        /// of the settings).
        #[arg(long)]
        url: Option<String>,
        /// With `opencode`: add this saved provider to the opencode config. With `--remove`, remove
        /// the block that Beaver added.
        #[arg(long, value_name = "PROVIDER_ID")]
        provider: Option<String>,
    },
    /// Start or stop `beaver serve` at login.
    Autostart {
        #[arg(value_enum)]
        action: Toggle,
    },
    /// Update Beaver to the newest release.
    Update {
        /// Only say if a newer release exists.
        #[arg(long)]
        check: bool,
    },
    /// Run the MCP server of delegation on standard input and output.
    Mcp,
    /// Show, or turn on or off, the anonymous usage report.
    Telemetry {
        #[arg(value_enum)]
        action: TelemetryAction,
    },
    /// Show, or turn on or off, the context notice of the Claude Code plugin.
    Nudge {
        #[arg(value_enum)]
        action: NudgeAction,
    },
    /// Set the mode of a saver of the Claude Code plugin.
    Saver {
        #[command(subcommand)]
        saver: SaverCmd,
    },
    /// Run a hook of a coding agent. Hooks read standard input and never fail.
    Hook {
        #[command(subcommand)]
        hook: Hook,
    },
}

#[derive(Subcommand)]
pub(crate) enum Hook {
    /// Tell the user to run /clear or /compact before a costly turn (UserPromptSubmit hook).
    ContextNudge,
    /// Record the model that Beaver would pick for a subagent (PreToolUse hook, tool `Agent`).
    /// It changes nothing.
    SubagentRoute,
}

#[derive(Subcommand)]
pub(crate) enum SaverCmd {
    /// The effort advice: off, shadow (a record only), ab (a test: half of the sessions see the
    /// advice), or on (every session sees the advice).
    Effort {
        /// off, shadow, ab, on, or status.
        mode: String,
    },
    /// The subagent route: off, shadow (a record only), or on (Beaver picks the model for each
    /// subagent).
    Route {
        /// off, shadow, on, or status.
        mode: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum NudgeAction {
    /// Say if the notice is on, and why.
    Status,
    /// Turn the notice on in the settings.
    On,
    /// Turn the notice off in the settings.
    Off,
}

#[derive(Subcommand)]
pub(crate) enum MeterAction {
    /// Check, in USD and in tokens, if a change lowered the cost: sessions before and after a date.
    Compare {
        /// First day of the "after" sessions, as YYYY-MM-DD (00:00 UTC).
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: String,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum TelemetryAction {
    /// Print the next report in full.
    Show,
    /// Say if the report is on, and why.
    Status,
    /// Turn the report on in the settings.
    On,
    /// Turn the report off in the settings.
    Off,
}

fn port_parser() -> clap::builder::RangedI64ValueParser<u16> {
    clap::value_parser!(u16).range(i64::from(MIN_PORT)..)
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Toggle {
    On,
    Off,
}
