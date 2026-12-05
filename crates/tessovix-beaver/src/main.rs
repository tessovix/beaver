//! `beaver` command line. With no command, it runs the proxy and the web page. The commands are
//! `serve`, `report`, `meter`, `ui`, `setup`, `autostart`, `update`, `mcp`, `telemetry`, `nudge`,
//! `saver` and `hook`.

use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use clap::{Parser, Subcommand, ValueEnum};
use jiff::tz::TimeZone;
use tessovix_beaver::paths::{data_dir, default_profile_path};
use tessovix_beaver::ports::MIN_PORT;
use tessovix_beaver::price::Prices;
use tessovix_beaver::report::Report;
use tessovix_beaver::setup::Agent;
use tessovix_beaver::{app, delegate, mcp, meter, update};

#[derive(Parser)]
#[command(
    name = "beaver",
    version,
    about = "Token meter and local proxy for coding agents",
    long_about = "Token meter and local proxy for coding agents. With no command, Beaver runs \
        the proxy and the web page, and opens the browser.",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Do not open the browser.
    #[arg(long)]
    no_open: bool,
    /// Port of the proxy (default: BEAVER_PORT, else the settings, else 4000).
    #[arg(long, value_name = "N", value_parser = port_parser())]
    port: Option<u16>,
    /// Port of the web page (default: BEAVER_UI_PORT, else the settings, else 4001).
    #[arg(long, value_name = "N", value_parser = port_parser())]
    ui_port: Option<u16>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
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
        /// Read only this log directory (default: the log directories of the agent). For
        /// opencode, the directory that holds opencode.db.
        #[arg(long)]
        dir: Option<PathBuf>,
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
enum Hook {
    /// Tell the user to run /clear or /compact before a costly turn (UserPromptSubmit hook).
    ContextNudge,
}

#[derive(Subcommand)]
enum SaverCmd {
    /// The effort advice: off, or shadow (a record only, no advice shows). `on` is not built.
    Effort {
        /// off or shadow.
        mode: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum NudgeAction {
    /// Say if the notice is on, and why.
    Status,
    /// Turn the notice on in the settings.
    On,
    /// Turn the notice off in the settings.
    Off,
}

#[derive(Subcommand)]
enum MeterAction {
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
enum TelemetryAction {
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
enum Toggle {
    On,
    Off,
}

/// The wait for the tasks that block, such as the update, when Beaver stops.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(1);

fn main() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("cannot start the runtime")?;
    let result = runtime.block_on(run());
    // The default drop waits for each blocking task: an update that waits for the network would
    // keep Beaver alive.
    runtime.shutdown_timeout(SHUTDOWN_WAIT);
    result
}

async fn run() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        // Standard output holds only the result of the command, such as JSON.
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    let Some(cmd) = cli.cmd else {
        return app::start(cli.port, cli.ui_port, !cli.no_open).await;
    };
    match cmd {
        Cmd::Serve {
            listen,
            profile,
            local_url,
            local_model,
        } => app::serve(listen, profile, local_url, local_model).await,
        Cmd::Setup {
            agent,
            remove,
            url,
            provider,
        } => setup_cmd(agent, remove, url, provider),
        Cmd::Autostart { action } => autostart_cmd(action),
        Cmd::Report {
            profile,
            max_context,
        } => report(profile, max_context),
        Cmd::Meter {
            agent,
            days,
            project,
            dir,
            breakdown,
            json,
            action,
        } => {
            let source = meter_source(agent, dir)?;
            match action {
                Some(MeterAction::Compare { since, json }) => compare_cmd(&source, &since, json),
                None => meter_cmd(source, days, project, breakdown, json),
            }
        }
        Cmd::Ui { listen, no_open } => app::page(listen, !no_open).await,
        Cmd::Update { check } => {
            println!("{}", update::command(check).await?);
            Ok(())
        }
        Cmd::Mcp => mcp_cmd().await,
        Cmd::Telemetry { action } => {
            println!("{}", telemetry_cmd(action)?);
            Ok(())
        }
        Cmd::Nudge { action } => {
            println!("{}", nudge_cmd(action)?);
            Ok(())
        }
        Cmd::Saver {
            saver: SaverCmd::Effort { mode },
        } => {
            println!("{}", app::saver::set_effort(&mode)?);
            Ok(())
        }
        Cmd::Hook {
            hook: Hook::ContextNudge,
        } => {
            // The exit code is always 0: any other code shows "hook failed" to the user.
            if let Some(output) = app::nudge::hook() {
                println!("{output}");
            }
            Ok(())
        }
    }
}

fn telemetry_cmd(action: TelemetryAction) -> Result<String> {
    match action {
        TelemetryAction::Show => app::telemetry::show(),
        TelemetryAction::Status => app::telemetry::status(),
        TelemetryAction::On => app::telemetry::set(true),
        TelemetryAction::Off => app::telemetry::set(false),
    }
}

fn nudge_cmd(action: NudgeAction) -> Result<String> {
    match action {
        NudgeAction::Status => app::nudge::status(),
        NudgeAction::On => app::nudge::set(true),
        NudgeAction::Off => app::nudge::set(false),
    }
}

fn data_dir_or_err() -> Result<PathBuf> {
    data_dir().ok_or_else(|| {
        anyhow!("cannot find data dir: set XDG_DATA_HOME or HOME (LOCALAPPDATA on Windows)")
    })
}

async fn mcp_cmd() -> Result<()> {
    let context = delegate::Context::from_env().ok_or_else(|| {
        anyhow!("cannot find the config and data directories: set HOME (APPDATA on Windows)")
    })?;
    mcp::run(context).await.context("the MCP server stopped")
}

fn report(profile: Option<PathBuf>, max_context: u64) -> Result<()> {
    let data = data_dir();
    let delegated = match &data {
        Some(dir) => delegation(dir)?,
        None => delegate::Summary::default(),
    };
    // With no `--profile`, a user of delegation alone has no profile file.
    let default_profile = profile.is_none();
    let path = match profile {
        Some(p) => p,
        None => default_profile_path(&data_dir_or_err()?),
    };
    match std::fs::File::open(&path) {
        Ok(file) => {
            let rep = Report::from_reader(BufReader::new(file), max_context)
                .context("cannot read profile")?;
            print!("{}", rep.render(max_context));
        }
        Err(e) if default_profile && e.kind() == io::ErrorKind::NotFound && delegated.calls > 0 => {
            println!("no proxy requests");
        }
        Err(e) => {
            return Err(e).with_context(|| format!("cannot open profile {}", path.display()));
        }
    }
    print!("{}", delegated.render());
    Ok(())
}

fn delegation(data: &Path) -> Result<delegate::Summary> {
    delegate::summary(&delegate::records_path(data)).context("cannot read the delegation records")
}

fn meter_source(format: meter::LogFormat, dir: Option<PathBuf>) -> Result<meter::Source> {
    if let Some(dir) = dir {
        let prices = data_dir()
            .as_deref()
            .map_or_else(Prices::default, Prices::load);
        let dirs = vec![format.location_in(dir)];
        return Ok(meter::Source::new(dirs, prices).with_format(format));
    }
    let dirs = format.default_dirs();
    if dirs.is_empty() {
        let variable = format.dir_variable();
        let or_set = variable.map_or_else(String::new, |name| format!(" or set {name}"));
        anyhow::bail!("no log directory exists: use --dir{or_set}");
    }
    // The saved hours, the notice events and the MCP servers are of the default locations only.
    Ok(meter::Source::of_default_locations(
        format,
        dirs,
        data_dir(),
        meter::home_dir(),
    ))
}

fn compare_cmd(source: &meter::Source, since: &str, json: bool) -> Result<()> {
    let compare = source.compare(since)?;
    if json {
        println!("{}", meter::compare_to_json(&compare)?);
    } else {
        print!("{}", meter::compare_to_text(&compare));
    }
    Ok(())
}

fn meter_cmd(
    source: meter::Source,
    days: u32,
    project: Option<String>,
    breakdown: bool,
    json: bool,
) -> Result<()> {
    if breakdown {
        let breakdown = source
            .breakdown(days, project)
            .context("cannot read the log directories")?;
        match json {
            true => println!("{}", meter::breakdown_to_json(&breakdown)?),
            false => print!("{}", meter::breakdown_to_text(&breakdown)),
        }
        return Ok(());
    }
    let summary = source
        .report(days, project)
        .context("cannot read the log directories")?;
    if json {
        println!("{}", meter::to_json(&summary)?);
    } else {
        print!("{}", meter::to_text(&summary, &TimeZone::system()));
    }
    Ok(())
}

fn setup_cmd(
    agent: Agent,
    remove: bool,
    url: Option<String>,
    provider: Option<String>,
) -> Result<()> {
    let message = match provider {
        Some(id) => app::setup_provider(agent, &id, url, remove)?,
        None => app::setup_agent(agent, url, remove)?,
    };
    println!("{message}");
    Ok(())
}

fn autostart_cmd(action: Toggle) -> Result<()> {
    println!("{}", app::set_autostart(matches!(action, Toggle::On))?);
    Ok(())
}
