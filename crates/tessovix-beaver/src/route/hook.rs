//! The hook `subagent-route`: it reads the `Agent` call and keeps a record. In mode `on` it can
//! print one JSON object that sets the model of the call.

use std::io::{Read, Write};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::RouteMode;
use super::advice::advise;
use super::classify::Advice;
use super::event::{RouteEvent, agent_name, append_route, read_route, route_path};
use super::kind::{TaskInput, classify};
use crate::paths::load_or_create_salt;
use crate::profile::salted_hash;
use crate::settings::Settings;

/// The variable that forces the route off when it is `0`.
pub const ROUTE_VAR: &str = "BEAVER_ROUTE";
/// The most bytes of standard input that the hook reads.
const MAX_INPUT_BYTES: u64 = 1024 * 1024;
const MAX_SESSION_CHARS: usize = 128;
/// The permission modes where the hook can add `permissionDecision: allow`. In any other mode
/// the user can want a question, so the hook never skips it.
const AUTO_PERMISSION_MODES: &[&str] = &["auto", "bypassPermissions", "acceptEdits", "dontAsk"];

/// The fields that the hook needs.
#[derive(Deserialize)]
struct Raw {
    session_id: Option<String>,
    permission_mode: Option<String>,
    tool_input: Option<Map<String, Value>>,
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

fn text<'a>(input: &'a Map<String, Value>, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The model name of an advice that changes the call.
fn model_of(advice: Advice) -> Option<&'static str> {
    match advice {
        Advice::Haiku => Some("haiku"),
        Advice::Sonnet => Some("sonnet"),
        Advice::KeepMain => None,
    }
}

/// The output of mode `on`: the full call with the new model.
fn updated_output(input: &Map<String, Value>, model: &str, permission_mode: &str) -> Value {
    let mut updated = input.clone();
    updated.insert("model".to_owned(), Value::String(model.to_owned()));
    let mut output = json!({"hookEventName": "PreToolUse", "updatedInput": updated});
    if AUTO_PERMISSION_MODES.contains(&permission_mode) {
        output["permissionDecision"] = json!("allow");
    }
    json!({"hookSpecificOutput": output})
}

/// Runs the hook. It prints only in mode `on`, and only when the model changes. Each failure is
/// silent: the hook never prints on an error.
pub fn run(stdin: impl Read, mut stdout: impl Write, host: &Host) {
    let mut mode = match &host.settings_file {
        Some(path) => Settings::load(path)
            .map(|s| s.saver.route)
            .unwrap_or_default(),
        None => RouteMode::default(),
    };
    if mode == RouteMode::Off || (host.env)(ROUTE_VAR).as_deref() == Some("0") {
        return;
    }
    let Some(data_dir) = host.data_dir.as_deref() else {
        return;
    };
    let file = route_path(data_dir);
    // A settings file that is edited by hand does not skip the gate.
    if mode == RouteMode::On && mode.check_gate(read_route(&file).len()).is_err() {
        mode = RouteMode::Shadow;
    }
    let mut bytes = Vec::new();
    if stdin.take(MAX_INPUT_BYTES).read_to_end(&mut bytes).is_err() {
        return;
    }
    let Ok(raw) = serde_json::from_slice::<Raw>(&bytes) else {
        return;
    };
    let (Some(session_id), Some(input)) = (raw.session_id, raw.tool_input) else {
        return;
    };
    if session_id.is_empty()
        || session_id.chars().count() > MAX_SESSION_CHARS
        || session_id.chars().any(char::is_control)
    {
        return;
    }
    let subagent_type = text(&input, "subagent_type");
    let call_model = input.get("model").and_then(Value::as_str);
    let kind = classify(&TaskInput {
        description: text(&input, "description"),
        prompt: text(&input, "prompt"),
        subagent_type,
        run_in_background: input
            .get("run_in_background")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    });
    let advised = advise(kind, agent_name(subagent_type), call_model);
    let Ok(salt) = load_or_create_salt(data_dir) else {
        return;
    };
    let mut event = RouteEvent::new(
        host.now_ms,
        salted_hash(&salt, &session_id),
        subagent_type,
        kind,
        call_model,
        advised,
    );
    let new_model = model_of(advised).filter(|model| Some(*model) != call_model);
    let output = match (mode, new_model) {
        (RouteMode::On, Some(model)) => Some(updated_output(
            &input,
            model,
            raw.permission_mode.as_deref().unwrap_or_default(),
        )),
        _ => None,
    };
    if mode == RouteMode::On {
        event = event.with_routed(output.is_some());
    }
    if append_route(&file, &event).is_err() {
        tracing::warn!("cannot save the record of the subagent route");
        return;
    }
    if let Some(output) = output {
        let _ = writeln!(stdout, "{output}");
    }
}
