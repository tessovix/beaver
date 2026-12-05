//! The default log location of each agent.

use std::path::{Path, PathBuf};

use super::format::LogFormat;
use super::opencode;

#[cfg(test)]
mod tests;

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;
type Exists<'a> = &'a dyn Fn(&Path) -> bool;

/// Session log directories of Claude Code. `$CLAUDE_CONFIG_DIR` (a comma list) gives
/// `<entry>/projects`.
///
/// Without it, the result has each of these that exists: `claude/projects` in `$XDG_CONFIG_HOME`
/// (else in `.config` in the home directory), and `.claude/projects` in the home directory
/// (`USERPROFILE` on Windows).
pub fn default_dirs() -> Vec<PathBuf> {
    default_dirs_of(LogFormat::ClaudeCode)
}

/// Log locations of `format`.
pub(super) fn default_dirs_of(format: LogFormat) -> Vec<PathBuf> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let exists = |path: &Path| match format {
        LogFormat::OpenCode => path.is_file(),
        _ => path.is_dir(),
    };
    dirs_with(format, cfg!(windows), &env, &exists)
}

fn dirs_with(format: LogFormat, windows: bool, env: Env, exists: Exists) -> Vec<PathBuf> {
    let home = || env(if windows { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let found: Vec<PathBuf> = match format {
        LogFormat::ClaudeCode => return claude_dirs(home(), env, exists),
        LogFormat::Codex => codex_dirs(home(), env),
        LogFormat::OpenCode => opencode::database_path(home(), env).into_iter().collect(),
        LogFormat::DeepSeekHarness => dsh_dir(home(), env).into_iter().collect(),
        LogFormat::CommandCode => home()
            .map(|h| h.join(".commandcode").join("projects"))
            .into_iter()
            .collect(),
        LogFormat::CopilotCli => copilot_dir(home(), env).into_iter().collect(),
    };
    found.into_iter().filter(|path| exists(path)).collect()
}

/// `sessions` and `archived_sessions` in `$CODEX_HOME`, else in `.codex` in the home directory.
fn codex_dirs(home: Option<PathBuf>, env: Env) -> Vec<PathBuf> {
    let codex = env("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".codex")));
    codex
        .iter()
        .flat_map(|c| ["sessions", "archived_sessions"].map(|name| c.join(name)))
        .collect()
}

/// `sessions` in `$DSH_HOME`, else in `.dsh` in the home directory. A blank variable is unset.
fn dsh_dir(home: Option<PathBuf>, env: Env) -> Option<PathBuf> {
    env("DSH_HOME")
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".dsh")))
        .map(|dsh| dsh.join("sessions"))
}

/// `session-state` in `$COPILOT_HOME`, else in `.copilot` in the home directory.
fn copilot_dir(home: Option<PathBuf>, env: Env) -> Option<PathBuf> {
    env("COPILOT_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".copilot")))
        .map(|copilot| copilot.join("session-state"))
}

/// A directory of the list counts also if it does not exist.
fn claude_dirs(home: Option<PathBuf>, env: Env, exists: Exists) -> Vec<PathBuf> {
    let projects = |config: PathBuf| config.join("projects");
    if let Some(list) = env("CLAUDE_CONFIG_DIR") {
        return list
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| projects(PathBuf::from(entry)))
            .collect();
    }
    let xdg = env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    let configs = [
        xdg.map(|c| c.join("claude")),
        home.map(|h| h.join(".claude")),
    ];
    configs
        .into_iter()
        .flatten()
        .map(projects)
        .filter(|dir| exists(dir))
        .collect()
}
