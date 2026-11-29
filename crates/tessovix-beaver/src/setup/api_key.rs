//! Claude Code setup needs an API key: Beaver does not accept a subscription sign-in.

use std::path::Path;

use anyhow::{Result, bail};
use serde_json::Value;

use super::Env;

const KEY_VAR: &str = "ANTHROPIC_API_KEY";
const HELPER_KEY: &str = "apiKeyHelper";

/// Fails unless Claude Code has an API key source in the environment or in `settings`, the text
/// of the settings file at `path`. It reads no credential file.
pub(super) fn require(settings: Option<&str>, path: &Path, env: Env) -> Result<()> {
    let settings: Value = settings
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let is_set = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|s| !s.is_empty());
    let found = env(KEY_VAR).is_some_and(|v| !v.is_empty())
        || is_set(settings.get("env").and_then(|env| env.get(KEY_VAR)))
        || is_set(settings.get(HELPER_KEY));
    if !found {
        bail!(
            "Beaver needs an Anthropic API key, because it does not accept a Claude subscription \
             sign-in. Set {KEY_VAR}, or set {HELPER_KEY} in {}.",
            path.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
