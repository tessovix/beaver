//! The MCP servers that are configured and have no call in the meter period.
//!
//! The tool name of an MCP call is `mcp__<server>__<tool>`. A plugin server is `<server>` =
//! `plugin_<plugin>_<server>`. Claude Code replaces each character of the server name that is not
//! a letter, a digit, `_`, or `-` with `_`. This code does the same before it compares names.
//!
//! The output holds server names only. It holds no path and no value of the configuration.

use std::collections::BTreeSet;

use serde::Serialize;

/// Prefix of the tool name of an MCP call.
const TOOL_PREFIX: &str = "mcp__";
/// Separator between the server and the tool in the tool name.
const PART_SEPARATOR: &str = "__";
/// Longest server name that the output shows.
const MAX_NAME_CHARS: usize = 100;

/// Advice that the logs prove: it holds no number.
const NOTE: &str = "The load of an MCP server is in the first request: its tool list. Removing a \
     server that you do not use lowers it. Beaver does not change your files.";

/// The configured MCP servers with no call, and the advice.
#[derive(Debug, Serialize)]
pub(in crate::meter) struct UnusedMcp {
    /// The names, sorted.
    pub(in crate::meter) servers: Vec<String>,
    pub(in crate::meter) note: &'static str,
}

impl UnusedMcp {
    /// `None` if `servers` is empty.
    pub(in crate::meter) fn new(servers: Vec<String>) -> Option<Self> {
        (!servers.is_empty()).then_some(Self {
            servers,
            note: NOTE,
        })
    }
}

/// The server name as Claude Code writes it in a tool name.
fn normalize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The server part of an MCP tool name. `None` if the name is not an MCP tool name.
fn server_of(tool: &str) -> Option<&str> {
    let rest = tool.strip_prefix(TOOL_PREFIX)?;
    Some(
        rest.split_once(PART_SEPARATOR)
            .map_or(rest, |(server, _)| server),
    )
}

/// The servers in `configured` that no name in `tool_names` calls, sorted by name. A name with a
/// control character, or a name that is too long, is not in the result.
pub(in crate::meter) fn unused_servers<'a>(
    configured: &BTreeSet<String>,
    tool_names: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let called: BTreeSet<&str> = tool_names.into_iter().filter_map(server_of).collect();
    configured
        .iter()
        .filter(|name| {
            name.chars().count() <= MAX_NAME_CHARS && !name.chars().any(char::is_control)
        })
        .filter(|name| !called.contains(normalize(name).as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
