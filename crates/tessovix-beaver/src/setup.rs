//! `beaver setup`: point a coding agent at the Beaver proxy by editing its config file.

use std::fs::{File, OpenOptions, Permissions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::container::Place;

const BACKUP_SUFFIX: &str = "beaver-bak";
const CODEX_KEY: &str = "openai_base_url";
const CLAUDE_PATH: [&str; 2] = ["env", "ANTHROPIC_BASE_URL"];
const OPENCODE_PATH: [&str; 4] = ["providers", "anthropic", "settings", "baseURL"];
const OPENCODE_SCHEMA: &str = "https://opencode.ai/config.json";

/// A coding agent that Beaver can configure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Agent {
    /// Claude Code.
    ClaudeCode,
    /// OpenAI Codex CLI.
    Codex,
    /// opencode.
    Opencode,
}

impl Agent {
    /// Each agent, in the order that Beaver shows them.
    pub const ALL: [Agent; 3] = [Agent::ClaudeCode, Agent::Codex, Agent::Opencode];

    /// The name of the agent for the user.
    pub fn name(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Opencode => "opencode",
        }
    }
}

/// Reads one environment variable. The caller gives it, so that tests use invented values.
pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn home_dir(windows: bool, env: Env) -> Result<PathBuf> {
    let var = if windows { "USERPROFILE" } else { "HOME" };
    env(var)
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("cannot find home dir: set {var}"))
}

/// Config file of `agent`. For opencode this is the `.json` path, even if it does not exist.
pub fn config_path(agent: Agent, windows: bool, env: Env) -> Result<PathBuf> {
    Ok(match agent {
        Agent::ClaudeCode => home_dir(windows, env)?.join(".claude/settings.json"),
        Agent::Codex => match env("CODEX_HOME") {
            Some(d) => PathBuf::from(d).join("config.toml"),
            None => home_dir(windows, env)?.join(".codex/config.toml"),
        },
        Agent::Opencode => match env("XDG_CONFIG_HOME") {
            Some(d) => PathBuf::from(d).join("opencode/opencode.json"),
            None => home_dir(windows, env)?.join(".config/opencode/opencode.json"),
        },
    })
}

/// The backup file of the config file at `path`.
fn backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_owned();
    backup.push(format!(".{BACKUP_SUFFIX}"));
    PathBuf::from(backup)
}

/// The file to write for `path`. A symbolic link gives its target, so that the rename never
/// replaces the link. A link with no target is an error.
fn resolve_link(path: &Path) -> Result<PathBuf> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => std::fs::canonicalize(path)
            .with_context(|| format!("{} is a link to a missing file", path.display())),
        _ => Ok(path.to_owned()),
    }
}

/// Writes `data` to `path` through a temp file in the same dir. Makes a backup of an existing
/// file first, if no backup exists. If `path` is a symbolic link, it writes the target.
fn write_with_backup(path: &Path, data: &str) -> Result<()> {
    let path = resolve_link(path)?;
    let path = path.as_path();
    let dir = path
        .parent()
        .ok_or_else(|| anyhow!("config path has no parent"))?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut tmp_name = path.file_name().map(|n| n.to_owned()).unwrap_or_default();
    tmp_name.push(format!(".beaver-tmp-{}", uuid::Uuid::new_v4().simple()));
    let tmp = dir.join(tmp_name);
    if path.exists() {
        let bak = backup_path(path);
        if !bak.exists() {
            std::fs::copy(path, &bak)
                .with_context(|| format!("cannot write backup {}", bak.display()))?;
        }
    }
    // Keep the mode of the old file (it can hold secrets).
    let old = match std::fs::metadata(path) {
        Ok(meta) => Some(meta.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let mut file =
        create_with_mode(&tmp, old).with_context(|| format!("cannot create {}", tmp.display()))?;
    let written = file
        .write_all(data.as_bytes())
        .with_context(|| format!("cannot write {}", tmp.display()));
    // Windows cannot rename an open file.
    drop(file);
    written
        .and_then(|()| {
            std::fs::rename(&tmp, path)
                .with_context(|| format!("cannot replace {}", path.display()))
        })
        .inspect_err(|_| {
            std::fs::remove_file(&tmp).ok();
        })
}

/// Creates the empty file `path` with its final mode: the mode of the `old` file, or else (Unix)
/// a mode that permits only the user. The data goes in after this step.
fn create_with_mode(path: &Path, old: Option<Permissions>) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    // The umask can remove bits at the creation, so set the old mode again.
    if let Some(old) = old
        && let Err(e) = file.set_permissions(old)
    {
        drop(file);
        std::fs::remove_file(path).ok();
        return Err(e);
    }
    Ok(file)
}

fn read_optional(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Applies or removes the setting for `agent` and returns a message for the user. `place` says
/// which files Beaver may edit.
pub fn run(agent: Agent, url: &str, remove: bool, place: &Place) -> Result<String> {
    run_with(agent, url, remove, cfg!(windows), &non_empty_env, place)
}

fn run_with(
    agent: Agent,
    url: &str,
    remove: bool,
    windows: bool,
    env: Env,
    place: &Place,
) -> Result<String> {
    apply(&plan(agent, url, remove, windows, env, place)?)
}

mod api_key;
mod edit;
mod manual;
mod plan;
mod provider;

pub use edit::{edit_json, edit_toml};
pub use manual::Unmanaged;
pub use plan::{Plan, State, Status, apply, plan, status};
pub use provider::run_provider;

#[cfg(test)]
mod tests;
