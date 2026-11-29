//! `beaver setup`: point a coding agent at the Beaver proxy by editing its config file.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use clap::ValueEnum;

/// Default proxy URL that agents use.
pub const DEFAULT_URL: &str = "http://127.0.0.1:4000";
const BACKUP_SUFFIX: &str = "beaver-bak";
const CODEX_KEY: &str = "openai_base_url";
const CLAUDE_PATH: [&str; 2] = ["env", "ANTHROPIC_BASE_URL"];
const OPENCODE_PATH: [&str; 4] = ["providers", "anthropic", "settings", "baseURL"];
const OPENCODE_SCHEMA: &str = "https://opencode.ai/config.json";

/// A coding agent that Beaver can configure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Agent {
    /// Claude Code.
    ClaudeCode,
    /// OpenAI Codex CLI.
    Codex,
    /// opencode.
    Opencode,
}

impl Agent {
    fn display(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Opencode => "opencode",
        }
    }
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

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

/// Writes `data` to `path` through a temp file in the same dir. Makes a backup of an existing
/// file first, if no backup exists.
fn write_with_backup(path: &Path, data: &str) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow!("config path has no parent"))?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut tmp_name = path.file_name().map(|n| n.to_owned()).unwrap_or_default();
    tmp_name.push(format!(".beaver-tmp-{}", uuid::Uuid::new_v4().simple()));
    let tmp = dir.join(tmp_name);
    if path.exists() {
        let mut bak = path.as_os_str().to_owned();
        bak.push(format!(".{BACKUP_SUFFIX}"));
        let bak = PathBuf::from(bak);
        if !bak.exists() {
            std::fs::copy(path, &bak)
                .with_context(|| format!("cannot write backup {}", bak.display()))?;
        }
    }
    std::fs::write(&tmp, data).with_context(|| format!("cannot write {}", tmp.display()))?;
    if let Ok(meta) = std::fs::metadata(path) {
        // Keep the mode of the old file (it can hold secrets).
        std::fs::set_permissions(&tmp, meta.permissions()).ok();
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        std::fs::remove_file(&tmp).ok();
        anyhow!("cannot replace {}: {e}", path.display())
    })
}

fn read_optional(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Applies or removes the setting for `agent` and returns a message for the user.
pub fn run(agent: Agent, url: &str, remove: bool) -> Result<String> {
    run_with(agent, url, remove, cfg!(windows), &non_empty_env)
}

fn run_with(agent: Agent, url: &str, remove: bool, windows: bool, env: Env) -> Result<String> {
    let url = url.trim_end_matches('/');
    let path = config_path(agent, windows, env)?;
    if agent == Agent::Opencode && !path.exists() && path.with_extension("jsonc").exists() {
        bail!(
            "found {} but no .json file; Beaver cannot edit JSONC. Add \
             providers.anthropic.settings.baseURL = \"{url}\" by hand.",
            path.with_extension("jsonc").display()
        );
    }
    let existing = read_optional(&path)?;
    let (key, value, new_text) = match agent {
        Agent::ClaudeCode => (
            CLAUDE_PATH.join("."),
            url.to_owned(),
            edit_json(existing.as_deref(), &CLAUDE_PATH, url, remove, None)?,
        ),
        Agent::Opencode => (
            OPENCODE_PATH.join("."),
            url.to_owned(),
            edit_json(
                existing.as_deref(),
                &OPENCODE_PATH,
                url,
                remove,
                Some(OPENCODE_SCHEMA),
            )?,
        ),
        Agent::Codex => (
            CODEX_KEY.to_owned(),
            format!("{url}/v1"),
            edit_toml(existing.as_deref().unwrap_or(""), url, remove),
        ),
    };
    if agent == Agent::ClaudeCode && !remove {
        api_key::require(existing.as_deref(), &path, env)?;
    }
    let name = agent.display();
    let Some(text) = new_text else {
        return Ok(if remove {
            format!("Nothing to remove in {}.", path.display())
        } else {
            format!(
                "{name} already uses Beaver ({key} = {value} in {}).",
                path.display()
            )
        });
    };
    write_with_backup(&path, &text)?;
    if remove {
        return Ok(format!(
            "Removed {key} in {}.\nRestart {name} to stop using Beaver.",
            path.display()
        ));
    }
    Ok(format!(
        "Set {key} = {value} in {}.\nRestart {name} to use Beaver.\n\
         Beaver must run: start `beaver serve` or run `beaver autostart on`.",
        path.display()
    ))
}

mod api_key;
mod edit;

pub use edit::{edit_json, edit_toml};

#[cfg(test)]
mod tests;
