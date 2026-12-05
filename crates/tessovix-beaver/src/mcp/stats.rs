//! The tool `beaver-stats`: the numbers of `beaver meter` and the delegation numbers of
//! `beaver report`, for the last days. It reads the meter and the delegation records only.
//!
//! The output holds counts, USD, token numbers, model names, names of tools, MCP servers and
//! programs, and fixed text. It holds no prompt, reply, path, session id, project name, or key.

use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::delegate;
use crate::meter::{CompareError, Source};

#[cfg(test)]
mod tests;

const DEFAULT_DAYS: u32 = 30;
const MAX_DAYS: u32 = 90;
const MAX_MODELS: usize = 10;
const MAX_TOOLS: usize = 15;
/// Most groups of the unused skills and agents that the output shows.
const MAX_LISTING_GROUPS: usize = 15;
/// Most rows of the `Bash` carry cost by program.
const MAX_PROGRAM_ROWS: usize = 9;
/// The longest name that the output shows.
const MAX_NAME_CHARS: usize = 100;
/// The meter keys that the output copies, in this order.
const KEYS: [&str; 13] = [
    "totals",
    "cache_hit_share",
    "token_types",
    "main",
    "subagents",
    "subagent_shadow",
    "startup",
    "unused_mcp",
    "unused_listings",
    "carry",
    "idle_gaps",
    "nudges",
    "note",
];
const ERROR: &str = "Beaver cannot read its numbers";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    days: Option<u32>,
    compare_since: Option<String>,
}

/// The checked arguments of a call.
pub(super) struct Call {
    pub(super) days: u32,
    /// The date (`YYYY-MM-DD`) for the compare block. The meter checks it when it runs.
    pub(super) compare_since: Option<String>,
}

/// The arguments of the call. Fails if `days` is not an integer from 1 to 90, or if another
/// argument is not known.
pub(super) fn call_of(value: Value) -> Result<Call, String> {
    let Arguments {
        days,
        compare_since,
    } = serde_json::from_value(value).map_err(|e| format!("the arguments are not correct: {e}"))?;
    let days = days.unwrap_or(DEFAULT_DAYS);
    if (1..=MAX_DAYS).contains(&days) {
        return Ok(Call {
            days,
            compare_since,
        });
    }
    Err(format!(
        "the arguments are not correct: days must be from 1 to {MAX_DAYS}"
    ))
}

/// A name that is safe to show: no control character, not too long.
fn is_clean(name: &str) -> bool {
    name.chars().count() <= MAX_NAME_CHARS && !name.chars().any(char::is_control)
}

/// The first `limit` rows of the list `key` whose text field `name_key` is clean.
fn rows(summary: &Value, key: &str, name_key: &str, limit: usize) -> Vec<Value> {
    let list = summary.get(key).and_then(Value::as_array);
    let clean = |row: &&Value| {
        let name = row.get(name_key).and_then(Value::as_str);
        name.is_some_and(is_clean)
    };
    let kept = list.into_iter().flatten().filter(clean);
    kept.take(limit).cloned().collect()
}

/// Removes each row of `field` in `object` whose `name_key` is not clean.
fn clean_field(object: &mut Value, field: &str, name_key: &str) {
    let Some(Value::Array(list)) = object.get_mut(field) else {
        return;
    };
    list.retain(|row| {
        let name = row.get(name_key).and_then(Value::as_str);
        name.is_some_and(is_clean)
    });
}

/// Keeps the first clean groups of the unused skills and agents, each with clean names only.
fn clean_listings(listings: &mut Value) {
    clean_field(listings, "groups", "name");
    let Some(Value::Array(groups)) = listings.get_mut("groups") else {
        return;
    };
    groups.truncate(MAX_LISTING_GROUPS);
    for group in groups {
        if let Some(Value::Array(names)) = group.get_mut("largest_unused") {
            names.retain(|name| name.as_str().is_some_and(is_clean));
        }
    }
}

/// The meter keys of `summary` and the delegation totals as one JSON text.
fn compose(
    summary: &Value,
    days: u32,
    delegation: &delegate::Summary,
    compare: Option<Value>,
) -> String {
    let mut out = Map::new();
    out.insert("days".to_owned(), json!(days));
    if let Some(mut compare) = compare {
        if compare
            .get("model")
            .and_then(Value::as_str)
            .is_some_and(|m| !is_clean(m))
        {
            compare.as_object_mut().map(|c| c.remove("model"));
        }
        out.insert("compare".to_owned(), compare);
    }
    for key in KEYS {
        if let Some(value) = summary.get(key) {
            out.insert(key.to_owned(), value.clone());
        }
    }
    out.insert(
        "models".to_owned(),
        rows(summary, "models", "model", MAX_MODELS).into(),
    );
    out.insert(
        "tools".to_owned(),
        rows(summary, "tools", "name", MAX_TOOLS).into(),
    );
    if let Some(shadow) = out.get_mut("subagent_shadow") {
        clean_field(shadow, "rows", "from");
    }
    if let Some(Value::Array(servers)) =
        out.get_mut("unused_mcp").and_then(|u| u.get_mut("servers"))
    {
        servers.retain(|name| name.as_str().is_some_and(is_clean));
    }
    if let Some(listings) = out.get_mut("unused_listings") {
        clean_listings(listings);
    }
    if let Some(programs) = out
        .get_mut("carry")
        .and_then(|c| c.get_mut("bash_programs"))
    {
        clean_field(programs, "rows", "name");
        if let Some(Value::Array(rows)) = programs.get_mut("rows") {
            rows.truncate(MAX_PROGRAM_ROWS);
        }
    }
    // The records have no date filter, so these numbers cover all time.
    out.insert(
        "delegation_all_time".to_owned(),
        json!({
            "calls": delegation.calls,
            "errors": delegation.errors,
            "passed": delegation.passed,
            "failed": delegation.failed,
            "no_result": delegation.no_result,
            "input_tokens": delegation.input_tokens,
            "output_tokens": delegation.output_tokens,
            "cost_usd": delegation.cost,
            "unknown_cost_calls": delegation.unknown_cost,
        }),
    );
    Value::Object(out).to_string()
}

/// The compare block for the date `since`. An error is a fixed text with no path.
fn compare_block(source: &Source, since: &str) -> Result<Value, String> {
    let compare = source.compare(since).map_err(|e| match e {
        CompareError::Read(_) => {
            tracing::warn!("beaver-stats cannot read the session logs");
            ERROR.to_owned()
        }
        other => format!("the arguments are not correct: {other}"),
    })?;
    serde_json::to_value(compare).map_err(|_| ERROR.to_owned())
}

/// Reads the meter and the delegation records. With `compare_since`, the output also holds the
/// compare block. An error is a fixed text with no path.
pub(super) fn stats(
    source: &Source,
    records: &Path,
    days: u32,
    compare_since: Option<&str>,
) -> Result<String, String> {
    // The text of an error can hold a path, so the program log gets only the part.
    let fail = |part: &str| {
        tracing::warn!(part, "beaver-stats cannot read");
        ERROR.to_owned()
    };
    let compare = compare_since
        .map(|since| compare_block(source, since))
        .transpose()?;
    let summary = source
        .report(days, None)
        .map_err(|_| fail("session logs"))?;
    let summary = serde_json::to_value(summary).map_err(|_| fail("summary"))?;
    let delegation = delegate::summary(records).map_err(|_| fail("delegation records"))?;
    Ok(compose(&summary, days, &delegation, compare))
}
