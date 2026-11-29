//! `beaverw`: windowless `beaver serve` for the Windows autostart entry.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use tessovix_beaver::serve::{self, DEFAULT_LISTEN};

#[derive(Parser)]
#[command(name = "beaverw", version, about = "Windowless Beaver proxy")]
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
        /// Address of your own OpenAI-compatible engine.
        #[arg(long, env = "BEAVER_LOCAL_URL", requires = "local_model")]
        local_url: Option<String>,
        /// A chat request for this model name goes to your engine.
        #[arg(long, env = "BEAVER_LOCAL_MODEL", requires = "local_url")]
        local_model: Option<String>,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let Cmd::Serve {
        listen,
        profile,
        local_url,
        local_model,
    } = Cli::parse().cmd;
    let local = serve::LocalBackend::from_settings(local_url, local_model)?;
    serve::run(&listen, profile, local).await
}
