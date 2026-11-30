//! `beaverw`: windowless `beaver serve` for the Windows autostart entry.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use tessovix_beaver::app;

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
        /// Address and port of the proxy (default: 127.0.0.1, or 0.0.0.0 in a container, with
        /// the port of BEAVER_PORT or of the settings).
        #[arg(long)]
        listen: Option<String>,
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
    app::serve(listen, profile, local_url, local_model).await
}
