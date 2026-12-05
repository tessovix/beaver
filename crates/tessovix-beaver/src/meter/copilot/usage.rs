//! The token counters of the GitHub Copilot CLI, in a usage record and in a shutdown event.

use serde_json::Value;

use super::super::parse::Tokens;

fn count(usage: &Value, key: &str) -> u64 {
    usage.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// The usage object of a usage record: `data.usage` if it is an object, else `data`.
pub(super) fn usage_of(data: &Value) -> &Value {
    data.get("usage").filter(|u| u.is_object()).unwrap_or(data)
}

/// The tokens of one usage object. The input includes the cache read and the cache write tokens.
/// The output includes the reasoning tokens.
pub(super) fn tokens(usage: &Value) -> Tokens {
    let (read, write) = (
        count(usage, "cacheReadTokens"),
        count(usage, "cacheWriteTokens"),
    );
    let new = count(usage, "inputTokens")
        .saturating_sub(read)
        .saturating_sub(write);
    Tokens([new, write, 0, read, count(usage, "outputTokens")])
}

/// (model, tokens) of each model of the `modelMetrics` of a shutdown event.
pub(super) fn shutdown_models(data: &Value) -> Vec<(&str, Tokens)> {
    let Some(metrics) = data.get("modelMetrics").and_then(Value::as_object) else {
        return Vec::new();
    };
    metrics
        .iter()
        .filter_map(|(model, metric)| {
            let usage = metric.get("usage").filter(|u| u.is_object())?;
            Some((model.as_str(), tokens(usage)))
        })
        .collect()
}
