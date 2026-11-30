//! The change that setup will make, and the state of each agent. Neither holds other file
//! content: a config file can hold API keys.

use std::fmt;
use std::path::PathBuf;

use anyhow::{Result, bail};
use serde::Serialize;

use super::manual::{CLAUDE_NOTE, Unmanaged, from_home};
use super::{
    Agent, CLAUDE_PATH, CODEX_KEY, Env, OPENCODE_PATH, OPENCODE_SCHEMA, api_key, backup_path,
    config_path, edit, read_optional, write_with_backup,
};
use crate::container::Place;

#[cfg(test)]
mod tests;

/// The change that setup will make to one config file.
#[derive(Clone, Serialize)]
pub struct Plan {
    /// The config file.
    pub path: PathBuf,
    /// The key that Beaver sets.
    pub key: String,
    /// The value of the key now.
    pub before: Option<String>,
    /// The new value. `None` for a removal.
    pub after: Option<String>,
    /// True if the file will change.
    pub changes: bool,
    /// True if the file does not exist and the change makes it.
    pub creates_file: bool,
    /// The backup that the change writes.
    pub backup: Option<PathBuf>,
    #[serde(skip)]
    agent: Agent,
    #[serde(skip)]
    new_text: Option<String>,
}

// Not derived: the new text of the file can hold keys.
impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plan")
            .field("path", &self.path)
            .field("key", &self.key)
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

/// How an agent is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The key holds the Beaver value.
    Connected,
    /// The key has no value.
    NotConnected,
    /// The key has a different value.
    Other,
    /// Beaver cannot read or edit the file.
    Unavailable,
    /// Beaver in a container cannot edit the file: the user changes it on the host.
    Manual,
}

/// The state of one agent.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// The config file. `None` if no home directory is known. With `Manual`, `~` is the home
    /// directory on the host.
    pub path: Option<PathBuf>,
    /// The key that Beaver sets.
    pub key: String,
    /// How the agent is set.
    pub state: State,
    /// The value of the key now. With `Manual`, the value to set.
    pub value: Option<String>,
    /// Why the agent is unavailable, or a note for `Manual`. It holds no file content.
    pub reason: Option<&'static str>,
}

fn key_of(agent: Agent) -> String {
    match agent {
        Agent::ClaudeCode => CLAUDE_PATH.join("."),
        Agent::Opencode => OPENCODE_PATH.join("."),
        Agent::Codex => CODEX_KEY.to_owned(),
    }
}

fn value_of(agent: Agent, url: &str) -> String {
    match agent {
        Agent::Codex => format!("{url}/v1"),
        Agent::ClaudeCode | Agent::Opencode => url.to_owned(),
    }
}

/// The value of the Beaver key in `text`, or why Beaver cannot read it.
fn current(agent: Agent, text: &str) -> Result<Option<String>, &'static str> {
    match agent {
        Agent::ClaudeCode => edit::json_value(text, &CLAUDE_PATH),
        Agent::Opencode => edit::json_value(text, &OPENCODE_PATH),
        Agent::Codex => Ok(edit::toml_value(text)),
    }
}

/// True if opencode has a JSONC file and no JSON file.
fn jsonc_only(agent: Agent, path: &std::path::Path) -> bool {
    agent == Agent::Opencode && !path.exists() && path.with_extension("jsonc").exists()
}

/// Computes the change for `agent`. Writes nothing.
///
/// Fails if Beaver cannot edit the file, or if Claude Code has no API key for a connection. In a
/// container, fails with [`Unmanaged`] if the user did not mount the directory of the file.
pub fn plan(
    agent: Agent,
    url: &str,
    remove: bool,
    windows: bool,
    env: Env,
    place: &Place,
) -> Result<Plan> {
    let url = url.trim_end_matches('/');
    let path = config_path(agent, windows, env)?;
    if !place.manages(&path) {
        let path = from_home(&path, env);
        return Err(Unmanaged::new(agent, &path, &value_of(agent, url), remove).into());
    }
    if jsonc_only(agent, &path) {
        bail!(
            "found {} but no .json file; Beaver cannot edit JSONC. Add \
             providers.anthropic.settings.baseURL = \"{url}\" by hand.",
            path.with_extension("jsonc").display()
        );
    }
    let existing = read_optional(&path)?;
    let text = existing.as_deref();
    let new_text = match agent {
        Agent::ClaudeCode => edit::edit_json(text, &CLAUDE_PATH, url, remove, None)?,
        Agent::Opencode => {
            edit::edit_json(text, &OPENCODE_PATH, url, remove, Some(OPENCODE_SCHEMA))?
        }
        Agent::Codex => edit::edit_toml(text.unwrap_or(""), url, remove),
    };
    if agent == Agent::ClaudeCode && !remove {
        api_key::require(text, &path, env)?;
    }
    let changes = new_text.is_some();
    let backup = backup_path(&path);
    let writes_backup = changes && existing.is_some() && !backup.exists();
    Ok(Plan {
        key: key_of(agent),
        before: text.and_then(|text| current(agent, text).ok().flatten()),
        after: (!remove).then(|| value_of(agent, url)),
        changes,
        creates_file: changes && existing.is_none(),
        backup: writes_backup.then_some(backup),
        agent,
        new_text,
        path,
    })
}

/// Writes the change of `plan` and returns a message for the user.
pub fn apply(plan: &Plan) -> Result<String> {
    let (name, key, path) = (plan.agent.name(), &plan.key, plan.path.display());
    let Some(text) = &plan.new_text else {
        return Ok(match &plan.after {
            None => format!("Nothing to remove in {path}."),
            Some(value) => format!("{name} already uses Beaver ({key} = {value} in {path})."),
        });
    };
    write_with_backup(&plan.path, text)?;
    Ok(match &plan.after {
        None => format!("Removed {key} in {path}.\nRestart {name} to stop using Beaver."),
        Some(value) => format!(
            "Set {key} = {value} in {path}.\nRestart {name} to use Beaver.\n\
             The Beaver proxy must run: start `beaver` or run `beaver autostart on`."
        ),
    })
}

/// Reads how `agent` is set, compared with the proxy at `url`.
pub fn status(agent: Agent, url: &str, windows: bool, env: Env, place: &Place) -> Status {
    let mut status = Status {
        path: None,
        key: key_of(agent),
        state: State::Unavailable,
        value: None,
        reason: None,
    };
    let Ok(path) = config_path(agent, windows, env) else {
        status.reason = Some("cannot find the home directory");
        return status;
    };
    let beaver = value_of(agent, url.trim_end_matches('/'));
    if !place.manages(&path) {
        status.path = Some(from_home(&path, env));
        status.state = State::Manual;
        status.value = Some(beaver);
        status.reason = (agent == Agent::ClaudeCode).then_some(CLAUDE_NOTE);
        return status;
    }
    let read = if jsonc_only(agent, &path) {
        Err("only a JSONC file exists, and Beaver cannot edit it")
    } else {
        match read_optional(&path) {
            Ok(Some(text)) => current(agent, &text),
            Ok(None) => Ok(None),
            Err(_) => Err("cannot read the file"),
        }
    };
    status.path = Some(path);
    match read {
        Ok(value) => {
            status.state = match &value {
                None => State::NotConnected,
                Some(value) if *value == beaver => State::Connected,
                Some(_) => State::Other,
            };
            status.value = value;
        }
        Err(reason) => status.reason = Some(reason),
    }
    status
}
