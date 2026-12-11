//! The payload of the usage report, and the pure function that builds it.
//!
//! Rules: no cost, no id, no path, no free text. A model name goes out only if it holds a row of
//! the default price table. A tool name goes out only if it is in [`TOOLS`]. All other names
//! become `other`.

use std::collections::BTreeMap;

use serde::Serialize;

use super::bucket::{range, share};
use super::savers::{SaverFacts, Savers};
use super::view::View;
use crate::price::Prices;

/// The version of the payload shape.
const SCHEMA: u32 = 2;
/// The agent of this payload.
const AGENT: &str = "claude-code";
/// The name for each name that is not on a list.
const OTHER: &str = "other";

/// Systems that the report names. The server keeps the same lists. Any other value is `other`.
const KNOWN_OS: [&str; 4] = ["linux", "macos", "windows", "freebsd"];
/// Processor families that the report names. Any other value is `other`.
const KNOWN_ARCH: [&str; 5] = ["x86_64", "x86", "aarch64", "arm", "riscv64"];

/// `value` if the report may name it, else `other`.
pub(super) fn known(value: &'static str, allowed: &[&str]) -> &'static str {
    if allowed.contains(&value) {
        value
    } else {
        OTHER
    }
}
/// The built-in tools of Claude Code. A name that is not here goes out as `other`.
const TOOLS: [&str; 12] = [
    "Bash",
    "Read",
    "Edit",
    "Write",
    "Grep",
    "Glob",
    "WebFetch",
    "WebSearch",
    "Agent",
    "TodoWrite",
    "NotebookEdit",
    "Skill",
];

/// The facts that the meter and the machine do not give in the summary.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Machine {
    pub(super) mcp_configured: u64,
    pub(super) plugins_enabled: u64,
    pub(super) delegation: Delegation,
    pub(super) savers: SaverFacts,
}

/// The counts of delegated tasks.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Delegation {
    /// Delegated requests.
    pub calls: u64,
    /// Tasks with the result "passed".
    pub passed: u64,
    /// Tasks with the result "failed".
    pub failed: u64,
}

/// The next usage report. Each field is a count, a range, or a fixed name.
#[derive(Debug, Serialize)]
pub struct Payload {
    schema: u32,
    /// ISO year and week of the UTC clock.
    week: String,
    beaver_version: &'static str,
    os: &'static str,
    arch: &'static str,
    agent: &'static str,
    totals: Totals,
    tokens: Tokens,
    cache_hit_share: String,
    models: Vec<ModelRow>,
    tools: Vec<ToolRow>,
    /// Range of the median size of the first prompt of a session. `None` if no session counts.
    startup_prompt_p50: Option<String>,
    mcp_servers: McpServers,
    plugins_enabled: u64,
    subagent_request_share: String,
    delegation: Delegation,
    /// Notices and effort advice of the week.
    savers: Savers,
}

#[derive(Debug, Serialize)]
struct Totals {
    requests: u64,
    sessions: u64,
    tool_failures: u64,
    failure_loops: u64,
}

/// Ranges of the token counts. Cache write holds both write types.
#[derive(Debug, Default, Serialize)]
struct Tokens {
    input: String,
    output: String,
    cache_read: String,
    cache_write: String,
}

#[derive(Debug, Serialize)]
struct ModelRow {
    model: String,
    requests: String,
}

#[derive(Debug, Serialize)]
struct ToolRow {
    tool: &'static str,
    calls: u64,
    failures: u64,
}

#[derive(Debug, Serialize)]
struct McpServers {
    configured: u64,
    unused: u64,
}

/// The row of `table` that `model` holds (the longest one), or `other`. The table is the default
/// one, so a row that the user added never goes out.
fn model_label(table: &Prices, model: &str) -> String {
    let lower = model.to_lowercase();
    if table.lookup(&lower, None).is_none() {
        return OTHER.to_owned();
    }
    table
        .names()
        .filter(|name| lower.contains(name))
        .max_by_key(|name| name.len())
        .map_or_else(|| OTHER.to_owned(), str::to_owned)
}

fn tokens_of(view: &View) -> Tokens {
    let sum = |names: &[&str]| -> u64 {
        view.token_types
            .iter()
            .filter(|t| names.contains(&t.name.as_str()))
            .fold(0, |sum, t| sum.saturating_add(t.tokens))
    };
    Tokens {
        input: range(sum(&["new input"])),
        output: range(sum(&["output"])),
        cache_read: range(sum(&["cache read"])),
        cache_write: range(sum(&["5 min write", "1 h write"])),
    }
}

fn models_of(view: &View) -> Vec<ModelRow> {
    let table = Prices::default();
    let mut requests: BTreeMap<String, u64> = BTreeMap::new();
    for row in &view.models {
        let total = requests.entry(model_label(&table, &row.model)).or_default();
        *total = total.saturating_add(row.requests);
    }
    requests
        .into_iter()
        .map(|(model, n)| ModelRow {
            model,
            requests: range(n),
        })
        .collect()
}

/// Calls and failures for each tool of the list, then `other`. A tool with no call is left out.
fn tools_of(view: &View) -> Vec<ToolRow> {
    let mut rows: Vec<ToolRow> = TOOLS
        .iter()
        .map(|&tool| ToolRow {
            tool,
            calls: 0,
            failures: 0,
        })
        .chain([ToolRow {
            tool: OTHER,
            calls: 0,
            failures: 0,
        }])
        .collect();
    for tool in &view.tools {
        let at = TOOLS
            .iter()
            .position(|name| *name == tool.name)
            .unwrap_or(TOOLS.len());
        rows[at].calls = rows[at].calls.saturating_add(tool.calls);
        rows[at].failures = rows[at].failures.saturating_add(tool.errors.unwrap_or(0));
    }
    rows.retain(|row| row.calls > 0);
    rows
}

impl Payload {
    /// Builds the payload from the meter numbers and the facts of the machine. Pure: the week
    /// comes from `unix_seconds`, the clock of the caller.
    pub(super) fn build(view: &View, machine: Machine, unix_seconds: i64) -> Self {
        let tools = tools_of(view);
        let requests = view.totals.requests;
        let subagent_share = match requests {
            0 => 0.0,
            n => view.subagents.requests as f64 / n as f64,
        };
        Self {
            schema: SCHEMA,
            week: super::week::iso_week(unix_seconds),
            beaver_version: env!("CARGO_PKG_VERSION"),
            os: known(std::env::consts::OS, &KNOWN_OS),
            arch: known(std::env::consts::ARCH, &KNOWN_ARCH),
            agent: AGENT,
            totals: Totals {
                requests,
                sessions: view.totals.sessions,
                tool_failures: tools.iter().map(|t| t.failures).sum(),
                failure_loops: view.failure_loops.unwrap_or(0),
            },
            tokens: tokens_of(view),
            cache_hit_share: share(view.cache_hit_share),
            models: models_of(view),
            tools,
            startup_prompt_p50: view.startup.as_ref().map(|s| range(s.median_tokens)),
            mcp_servers: McpServers {
                configured: machine.mcp_configured,
                unused: view
                    .unused_mcp
                    .as_ref()
                    .map_or(0, |unused| unused.servers.len() as u64),
            },
            plugins_enabled: machine.plugins_enabled,
            subagent_request_share: share(subagent_share),
            delegation: machine.delegation,
            savers: Savers::of(&machine.savers),
        }
    }
}
