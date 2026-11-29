//! `beaver` command line: `serve` (passthrough proxy + profile), `report`, `meter` and `ui`.

use std::io::BufReader;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use clap::{Parser, Subcommand, ValueEnum};
use tessovix_beaver::paths::{data_dir, default_profile_path};
use tessovix_beaver::price::Prices;
use tessovix_beaver::report::Report;
use tessovix_beaver::serve::{self, DEFAULT_LISTEN};
use tessovix_beaver::setup::{Agent, DEFAULT_URL};
use tessovix_beaver::{autostart, meter, setup, ui};

#[derive(Parser)]
#[command(
    name = "beaver",
    version,
    about = "Token meter and local proxy for coding agents"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the passthrough proxy.
    Serve {
        #[arg(long, default_value = DEFAULT_LISTEN)]
        listen: String,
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
    /// Print statistics from the request profile of the proxy.
    Report {
        #[arg(long)]
        profile: Option<PathBuf>,
        /// Context size (tokens) a local model could handle.
        #[arg(long, default_value_t = 32_000)]
        max_context: u64,
    },
    /// Show where the tokens and the money go in the local Claude Code logs.
    Meter {
        /// Count only the last N days.
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..))]
        days: u32,
        /// Count only lines whose working directory contains TEXT.
        #[arg(long, value_name = "TEXT")]
        project: Option<String>,
        /// Read only this log directory (default: the Claude Code log directories).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Open a local web page that shows the meter report.
    Ui {
        /// Loopback address and port of the page.
        #[arg(long, default_value = ui::DEFAULT_UI_LISTEN)]
        listen: String,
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
        /// Proxy URL that the agent uses.
        #[arg(long, default_value = DEFAULT_URL)]
        url: String,
    },
    /// Start or stop `beaver serve` at login.
    Autostart {
        #[arg(value_enum)]
        action: Toggle,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Toggle {
    On,
    Off,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        // Standard output holds only the result of the command, such as JSON.
        .with_writer(std::io::stderr)
        .init();
    match Cli::parse().cmd {
        Cmd::Serve {
            listen,
            profile,
            local_url,
            local_model,
        } => {
            let local = serve::LocalBackend::from_settings(local_url, local_model)?;
            serve::run(&listen, profile, local).await
        }
        Cmd::Setup { agent, remove, url } => setup_cmd(agent, remove, &url),
        Cmd::Autostart { action } => autostart_cmd(action),
        Cmd::Report {
            profile,
            max_context,
        } => report(profile, max_context),
        Cmd::Meter {
            days,
            project,
            dir,
            json,
        } => meter_cmd(days, project, dir, json),
        Cmd::Ui { listen, no_open } => ui::run(&listen, !no_open, meter_source(None)?).await,
    }
}

fn data_dir_or_err() -> Result<PathBuf> {
    data_dir().ok_or_else(|| {
        anyhow!("cannot find data dir: set XDG_DATA_HOME or HOME (LOCALAPPDATA on Windows)")
    })
}

fn report(profile: Option<PathBuf>, max_context: u64) -> Result<()> {
    let path = match profile {
        Some(p) => p,
        None => default_profile_path(&data_dir_or_err()?),
    };
    let file = std::fs::File::open(&path)
        .with_context(|| format!("cannot open profile {}", path.display()))?;
    let rep =
        Report::from_reader(BufReader::new(file), max_context).context("cannot read profile")?;
    print!("{}", rep.render(max_context));
    Ok(())
}

fn meter_source(dir: Option<PathBuf>) -> Result<meter::Source> {
    let dirs = dir.map_or_else(meter::default_dirs, |d| vec![d]);
    if dirs.is_empty() {
        anyhow::bail!("no log directory exists: use --dir or set CLAUDE_CONFIG_DIR");
    }
    let prices = data_dir().map_or_else(Prices::default, |d| Prices::load(&d));
    Ok(meter::Source::new(dirs, prices))
}

fn meter_cmd(days: u32, project: Option<String>, dir: Option<PathBuf>, json: bool) -> Result<()> {
    let summary = meter_source(dir)?
        .report(days, project)
        .context("cannot read the log directories")?;
    if json {
        println!("{}", meter::to_json(&summary)?);
    } else {
        print!("{}", meter::to_text(&summary));
    }
    Ok(())
}

fn setup_cmd(agent: Agent, remove: bool, url: &str) -> Result<()> {
    println!("{}", setup::run(agent, url, remove)?);
    Ok(())
}

fn autostart_cmd(action: Toggle) -> Result<()> {
    println!("{}", autostart::set(matches!(action, Toggle::On))?);
    Ok(())
}
