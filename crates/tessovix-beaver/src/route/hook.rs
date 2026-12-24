//! The hook `subagent-route`: it reads the `Agent` call and keeps a record. It prints nothing.

use std::io::Read;
use std::path::PathBuf;

use serde::Deserialize;

use super::RouteMode;
use super::classify::{advise, classify};
use super::event::{RouteEvent, append_route, route_path};
use crate::paths::load_or_create_salt;
use crate::profile::salted_hash;
use crate::settings::Settings;

/// The variable that forces the route off when it is `0`.
pub const ROUTE_VAR: &str = "BEAVER_ROUTE";
/// The most bytes of standard input that the hook reads.
const MAX_INPUT_BYTES: u64 = 1024 * 1024;
const MAX_SESSION_CHARS: usize = 128;

/// The fields that the hook needs. The field `prompt` has no field here, so serde skips it.
#[derive(Deserialize)]
struct Raw {
    session_id: Option<String>,
    tool_input: Option<ToolInput>,
}

#[derive(Deserialize)]
struct ToolInput {
    description: Option<String>,
    subagent_type: Option<String>,
    model: Option<String>,
}

/// What the hook reads and writes. The tests give made-up values.
pub struct Host<'a> {
    /// The settings file. `None`: the settings have their defaults.
    pub settings_file: Option<PathBuf>,
    /// The data directory. `None`: the hook keeps no record.
    pub data_dir: Option<PathBuf>,
    /// The time now, in Unix milliseconds.
    pub now_ms: u64,
    /// The environment variables.
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

/// The result of a hook run.
pub struct HookResult {
    /// JSON to print to stdout: a tool_input override. `None` for no output.
    pub output: Option<String>,
}

/// Runs the hook. In shadow mode it records the advice and prints nothing. In on mode it also
/// prints JSON that overrides the model of the subagent. Each failure is silent.
pub fn run(stdin: impl Read, host: &Host) -> HookResult {
    let no_output = HookResult { output: None };
    let mode = match &host.settings_file {
        Some(path) => Settings::load(path)
            .map(|s| s.saver.route)
            .unwrap_or_default(),
        None => RouteMode::default(),
    };
    if mode == RouteMode::Off || (host.env)(ROUTE_VAR).as_deref() == Some("0") {
        return no_output;
    }
    let Some(data_dir) = host.data_dir.as_deref() else {
        return no_output;
    };
    let mut bytes = Vec::new();
    if stdin.take(MAX_INPUT_BYTES).read_to_end(&mut bytes).is_err() {
        return no_output;
    }
    let Ok(raw) = serde_json::from_slice::<Raw>(&bytes) else {
        return no_output;
    };
    let (Some(session_id), Some(input)) = (raw.session_id, raw.tool_input) else {
        return no_output;
    };
    if session_id.is_empty()
        || session_id.chars().count() > MAX_SESSION_CHARS
        || session_id.chars().any(char::is_control)
    {
        return no_output;
    }
    let subagent_type = input.subagent_type.unwrap_or_default();
    let kind = classify(&input.description.unwrap_or_default(), &subagent_type);
    let advised = advise(kind, input.model.as_deref());
    let Ok(salt) = load_or_create_salt(data_dir) else {
        return no_output;
    };
    let event = RouteEvent::new(
        host.now_ms,
        salted_hash(&salt, &session_id),
        &subagent_type,
        kind,
        input.model.as_deref(),
        advised,
    );
    if append_route(&route_path(data_dir), &event).is_err() {
        tracing::warn!("cannot save the record of the subagent route");
    }
    if mode == RouteMode::On {
        if let Some(model) = model_name(advised) {
            return HookResult {
                output: Some(format!(r#"{{"tool_input":{{"model":"{model}"}}}}"#)),
            };
        }
    }
    no_output
}

/// The model alias for the advised model. `None` for KeepMain: no override.
fn model_name(advised: super::classify::Advice) -> Option<&'static str> {
    match advised {
        super::classify::Advice::Haiku => Some("haiku"),
        super::classify::Advice::Sonnet => Some("sonnet"),
        super::classify::Advice::KeepMain => None,
    }
}
