//! The tool `beaver-stats`: the numbers of `beaver meter` and the delegation numbers of
//! `beaver report`, for the last days. It reads the meter and the delegation records only.
//!
//! The output holds counts, USD, token numbers, model names, names of tools and MCP servers, and
//! fixed text. It holds no prompt, reply, path, session id, project name, or key.

use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::delegate;
use crate::meter::Source;

#[cfg(test)]
mod tests;

const DEFAULT_DAYS: u32 = 30;
const MAX_DAYS: u32 = 90;
const MAX_MODELS: usize = 10;
const MAX_TOOLS: usize = 15;
/// The longest name that the output shows.
const MAX_NAME_CHARS: usize = 100;
/// The meter keys that the output copies, in this order.
const KEYS: [&str; 11] = [
    "totals",
    "cache_hit_share",
    "token_types",
    "main",
    "subagents",
    "subagent_shadow",
    "startup",
    "unused_mcp",
    "carry",
    "idle_gaps",
    "note",
];
const ERROR: &str = "Beaver cannot read its numbers";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    days: Option<u32>,
}

/// The number of days of the call. Fails if the value is not an integer from 1 to 90.
pub(super) fn days_of(value: Value) -> Result<u32, String> {
    let Arguments { days } =
        serde_json::from_value(value).map_err(|e| format!("the arguments are not correct: {e}"))?;
    let days = days.unwrap_or(DEFAULT_DAYS);
    if (1..=MAX_DAYS).contains(&days) {
        return Ok(days);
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

/// The meter keys of `summary` and the delegation totals as one JSON text.
fn compose(summary: &Value, days: u32, delegation: &delegate::Summary) -> String {
    let mut out = Map::new();
    out.insert("days".to_owned(), json!(days));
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

/// Reads the meter and the delegation records. An error is a fixed text with no path.
pub(super) fn stats(source: &Source, records: &Path, days: u32) -> Result<String, String> {
    // The text of an error can hold a path, so the program log gets only the part.
    let fail = |part: &str| {
        tracing::warn!(part, "beaver-stats cannot read");
        ERROR.to_owned()
    };
    let summary = source
        .report(days, None)
        .map_err(|_| fail("session logs"))?;
    let summary = serde_json::to_value(summary).map_err(|_| fail("summary"))?;
    let delegation = delegate::summary(records).map_err(|_| fail("delegation records"))?;
    Ok(compose(&summary, days, &delegation))
}
