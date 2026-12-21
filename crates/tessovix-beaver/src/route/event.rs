//! The record of the route: one JSON line for each `Agent` call.

use std::collections::BTreeMap;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::classify::{Advice, TaskKind};

const ROUTE_FILE: &str = "route-shadow.jsonl";
/// The most bytes of the route file. At this size Beaver adds no more lines.
pub const MAX_ROUTE_BYTES: u64 = 2 * 1024 * 1024;
/// The agent types of Claude Code. Any other type is a name of the user, so it is not kept.
const KNOWN_AGENTS: &[&str] = &[
    "general-purpose",
    "Explore",
    "Plan",
    "claude-code-guide",
    "statusline-setup",
];
const KNOWN_MODELS: &[&str] = &["sonnet", "opus", "haiku", "fable"];
const CUSTOM: &str = "custom";
const OTHER: &str = "other";

/// One record. It holds no description, no prompt, and no path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteEvent {
    /// The time, in Unix milliseconds.
    pub ts_ms: u64,
    /// The salted hash of the session id.
    pub session: String,
    /// The agent type, or `custom`.
    pub agent: String,
    /// The kind of the task.
    pub kind: TaskKind,
    /// The model alias that the caller set, or `other`. `None`: the caller set none.
    pub explicit_model: Option<String>,
    /// The model that Beaver would pick.
    pub advised: Advice,
    /// In mode `on`: true if the hook changed the model of the call. Old files have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routed: Option<bool>,
}

/// The agent type from the fixed list, or `custom`. The list is the same for the record and the
/// advice.
pub fn agent_name(subagent_type: &str) -> &'static str {
    KNOWN_AGENTS
        .iter()
        .find(|known| **known == subagent_type)
        .copied()
        .unwrap_or(CUSTOM)
}

impl RouteEvent {
    /// Builds a record. The agent type and the model alias go through an allowlist.
    pub fn new(
        ts_ms: u64,
        session: String,
        subagent_type: &str,
        kind: TaskKind,
        explicit_model: Option<&str>,
        advised: Advice,
    ) -> Self {
        let agent = agent_name(subagent_type);
        let explicit_model = explicit_model.map(|model| {
            if KNOWN_MODELS.contains(&model) {
                model
            } else {
                OTHER
            }
            .to_owned()
        });
        Self {
            ts_ms,
            session,
            agent: agent.to_owned(),
            kind,
            explicit_model,
            advised,
            routed: None,
        }
    }

    /// The record with the field `routed` set.
    pub fn with_routed(mut self, routed: bool) -> Self {
        self.routed = Some(routed);
        self
    }
}

/// The route file in the data directory `dir`.
pub fn route_path(dir: &Path) -> PathBuf {
    dir.join(ROUTE_FILE)
}

/// Adds one line. A file of 2 MiB or more gets no new line.
pub fn append_route(path: &Path, event: &RouteEvent) -> io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= MAX_ROUTE_BYTES) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = serde_json::to_string(event).map_err(io::Error::other)?;
    text.push('\n');
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    // One write, so that the lines of two processes do not mix.
    options.open(path)?.write_all(text.as_bytes())
}

/// The records of the file, the oldest first. A line that is not valid does not count.
pub fn read_route(path: &Path) -> Vec<RouteEvent> {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path)
        .and_then(|file| file.take(MAX_ROUTE_BYTES + 4096).read_to_end(&mut bytes));
    if read.is_err() {
        return Vec::new();
    }
    bytes
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// The counts of the records.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SubagentSummary {
    /// The count for each kind of task.
    pub by_kind: BTreeMap<String, u64>,
    /// The count for each advised model.
    pub by_advice: BTreeMap<String, u64>,
}

/// Counts the records for each kind and for each advised model.
pub fn summarize_route(events: &[RouteEvent]) -> SubagentSummary {
    let mut summary = SubagentSummary::default();
    for event in events {
        for (map, value) in [
            (&mut summary.by_kind, serde_json::to_value(event.kind)),
            (&mut summary.by_advice, serde_json::to_value(event.advised)),
        ] {
            if let Ok(serde_json::Value::String(name)) = value {
                *map.entry(name).or_default() += 1;
            }
        }
    }
    summary
}
