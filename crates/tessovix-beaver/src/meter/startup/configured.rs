//! The MCP server names that Claude Code has in its configuration. Read only.
//!
//! The code reads key names only. A parser type with `IgnoredAny` drops each value at once, so no
//! token, argument, URL, or path of a server is kept or printed. A missing or invalid file gives
//! no names.
//!
//! Sources, under the home directory:
//! - `.claude.json`: `mcpServers`, at the top and in each project.
//! - `.claude/settings.json`: `mcpServers`, and `enabledPlugins`.
//! - `.mcp.json` in the directory of each enabled plugin, found with
//!   `.claude/plugins/installed_plugins.json`. A plugin server has the name
//!   `plugin_<plugin>_<server>`, as in the tool names.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::IgnoredAny;

/// Largest configuration file that the code reads.
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// Reads a whole file. `None` if it cannot be read. Tests give their own reader.
pub(in crate::meter) type Reader<'a> = &'a dyn Fn(&Path) -> Option<Vec<u8>>;

/// The reader of the real file system, with a size limit.
pub(in crate::meter) fn read_file(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The home directory of the user. `None` if the variable is not set.
pub fn home_dir() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

type Names = HashMap<String, IgnoredAny>;

#[derive(Deserialize, Default)]
struct ServerList {
    #[serde(rename = "mcpServers", default)]
    servers: Names,
}

#[derive(Deserialize, Default)]
struct ClaudeJson {
    #[serde(rename = "mcpServers", default)]
    servers: Names,
    #[serde(default)]
    projects: HashMap<String, ServerList>,
}

#[derive(Deserialize, Default)]
struct EnabledPlugins {
    #[serde(rename = "enabledPlugins", default)]
    enabled: HashMap<String, bool>,
}

#[derive(Deserialize, Default)]
struct Installed {
    #[serde(default)]
    plugins: HashMap<String, Vec<Install>>,
}

#[derive(Deserialize)]
struct Install {
    #[serde(rename = "installPath")]
    path: Option<PathBuf>,
}

fn parse<'a, T: Deserialize<'a> + Default>(bytes: &'a [u8]) -> T {
    // The parse error can quote the file, so the code drops it.
    serde_json::from_slice(bytes).unwrap_or_default()
}

/// The names of the servers of a `.mcp.json`: under `mcpServers`, or at the top.
fn plugin_servers(bytes: &[u8]) -> Names {
    let wrapped: ServerList = parse(bytes);
    if !wrapped.servers.is_empty() {
        return wrapped.servers;
    }
    let top: Names = parse(bytes);
    // A file with no `mcpServers` and other keys lists no server of this form.
    top.into_iter()
        .filter(|(name, _)| name != "mcpServers")
        .collect()
}

/// The prefix of the key of the Beaver plugin in `enabledPlugins`: `beaver@<marketplace>`.
const PLUGIN_PREFIX: &str = "beaver@";

/// True if `.claude/settings.json` under `home` turns on a plugin with a key `beaver@...`.
/// A missing or invalid file gives false.
pub(in crate::meter) fn plugin_enabled(home: &Path, read: Reader) -> bool {
    let Some(bytes) = read(&home.join(".claude/settings.json")) else {
        return false;
    };
    let plugins: EnabledPlugins = parse(&bytes);
    plugins
        .enabled
        .iter()
        .any(|(key, on)| *on && key.starts_with(PLUGIN_PREFIX))
}

/// [`plugin_enabled`] on the real file system.
pub fn beaver_plugin_enabled(home: &Path) -> bool {
    plugin_enabled(home, &read_file)
}

/// The number of enabled plugins in `.claude/settings.json` under `home`. The code counts keys
/// and keeps no name.
pub fn enabled_plugin_count(home: &Path) -> u64 {
    let Some(bytes) = read_file(&home.join(".claude/settings.json")) else {
        return 0;
    };
    let plugins: EnabledPlugins = parse(&bytes);
    plugins.enabled.values().filter(|on| **on).count() as u64
}

/// The number of configured MCP servers under `home`. The code keeps no name.
pub fn configured_server_count(home: &Path) -> u64 {
    configured_servers(home, &read_file).len() as u64
}

/// The configured server names under `home`.
pub(in crate::meter) fn configured_servers(home: &Path, read: Reader) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Some(bytes) = read(&home.join(".claude.json")) {
        let file: ClaudeJson = parse(&bytes);
        names.extend(file.servers.into_keys());
        names.extend(
            file.projects
                .into_values()
                .flat_map(|p| p.servers.into_keys()),
        );
    }
    let Some(bytes) = read(&home.join(".claude/settings.json")) else {
        return names;
    };
    let list: ServerList = parse(&bytes);
    names.extend(list.servers.into_keys());
    let plugins: EnabledPlugins = parse(&bytes);
    let enabled: Vec<&str> = plugins
        .enabled
        .iter()
        .filter(|(_, on)| **on)
        .map(|(key, _)| key.split('@').next().unwrap_or_default())
        .collect();
    if enabled.is_empty() {
        return names;
    }
    add_plugin_servers(&mut names, home, read, &enabled);
    names
}

fn add_plugin_servers(names: &mut BTreeSet<String>, home: &Path, read: Reader, enabled: &[&str]) {
    let Some(bytes) = read(&home.join(".claude/plugins/installed_plugins.json")) else {
        return;
    };
    let installed: Installed = parse(&bytes);
    for (key, installs) in installed.plugins {
        let plugin = key.split('@').next().unwrap_or_default();
        if !enabled.contains(&plugin) {
            continue;
        }
        for dir in installs.into_iter().filter_map(|i| i.path) {
            let Some(bytes) = read(&dir.join(".mcp.json")) else {
                continue;
            };
            names.extend(
                plugin_servers(&bytes)
                    .into_keys()
                    .map(|server| format!("plugin_{plugin}_{server}")),
            );
        }
    }
}

#[cfg(test)]
mod tests;
