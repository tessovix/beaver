//! Delegation: a coding agent gives a task to a model of a saved provider. The task and the
//! files that it names go to that provider, only if the user turns delegation on for it.
//!
//! No error message, log line, or record holds a key, a task, or reply text.

use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::models::ModelsError;
use crate::paths::{config_dir, data_dir};
use crate::ports::PROXY_PORT_VAR;
use crate::providers::{Provider, ProviderError, ProviderFile, Store};
use crate::settings::settings_path;

mod files;
mod list;
mod prompt;
mod record;
mod rules;
mod run;
mod secrets;
mod send;

pub use list::{Query, list};
pub use record::{Summary, records_path, summary};
pub use rules::FileRule;
pub use run::{Task, delegate, verdict};
pub use secrets::SecretKind;
pub use send::SendError;

const PROJECT_VAR: &str = "CLAUDE_PROJECT_DIR";
const TURN_ON: &str = "To turn it on: run `beaver`, open the Providers page, and turn on \
     \"Allow delegation\" for a provider.";

/// Why a tool of delegation fails. No message holds a key or file content.
#[derive(Debug, thiserror::Error)]
pub enum DelegateError {
    /// A value of the call breaks a rule.
    #[error("{0}")]
    Input(&'static str),
    /// No provider has delegation on.
    #[error("Delegation is off for each provider. {TURN_ON}")]
    Off,
    /// The named provider has delegation off.
    #[error("Delegation is off for the provider {0}. {TURN_ON}")]
    OffFor(String),
    /// No provider has this name or id.
    #[error("no saved provider has this name or id")]
    NoProvider,
    /// More than one provider can take the task.
    #[error("set \"provider\" to one of these: {0}")]
    Choose(String),
    /// The provider file or the master key.
    #[error(transparent)]
    Providers(#[from] ProviderError),
    /// The model lists.
    #[error(transparent)]
    Models(#[from] ModelsError),
    /// The provider has no key that Beaver can use.
    #[error("the provider has no enabled key that Beaver can read. See the Providers page")]
    NoKey,
    /// Beaver cannot read each saved key, so it cannot search for them.
    #[error(
        "Beaver cannot read each saved key, so it sends nothing. Remove the key that the \
         Providers page shows as not readable"
    )]
    Unreadable,
    /// The saved key would go to the proxy, and from there to the default provider.
    #[error("the provider address is this machine at the port of the proxy")]
    OwnAddress,
    /// "Free only" with no list that is new enough.
    #[error(
        "Free only: Beaver has no model list of this provider from the last 24 hours. Update \
         the model list on the Providers page of Beaver"
    )]
    OldList,
    /// "Free only" with a model that is not free.
    #[error(
        "Free only: the model is not a free model of this provider. Use beaver-models with \
         \"free\": true"
    )]
    NotFree,
    /// The task holds a secret.
    #[error("the task holds {0}. Remove it")]
    TaskSecret(SecretKind),
    /// The project directory is not usable.
    #[error(
        "Beaver reads files only inside a project directory that is not the file system root, \
         the home directory, or a parent of it"
    )]
    Root,
    /// One file breaks a rule.
    #[error("refused the file {path}: {rule}")]
    File {
        /// The path of the caller.
        path: String,
        /// The rule.
        rule: FileRule,
    },
    /// The request to the provider failed.
    #[error("delegation {id} failed: {error}")]
    Send {
        /// The id of the record.
        id: String,
        /// The problem.
        error: SendError,
    },
    /// The records.
    #[error("cannot read or write the delegation records")]
    Records(#[source] io::Error),
    /// No record has the id.
    #[error("no delegated task has this id")]
    UnknownId,
    /// A task of this program stopped.
    #[error("Beaver cannot complete the call")]
    Stopped,
}

/// The places and the values that the tools use. Each call reads the files again.
pub struct Context {
    /// The saved providers.
    pub store: Store,
    /// The settings file.
    pub settings_path: PathBuf,
    /// The delegation records.
    pub records: PathBuf,
    /// The value of `BEAVER_PORT`.
    pub proxy_port: Option<String>,
    /// The value of `CLAUDE_PROJECT_DIR`.
    pub project_dir: Option<PathBuf>,
    /// The directory of the program.
    pub current_dir: Option<PathBuf>,
    /// The home directory of the user.
    pub home: Option<PathBuf>,
}

impl Context {
    /// The values of this process. `None`: the config or data directory is not known.
    pub fn from_env() -> Option<Self> {
        let (config, data) = (config_dir()?, data_dir()?);
        let path = |name: &str| {
            let value = std::env::var_os(name).filter(|value| !value.is_empty());
            value.map(PathBuf::from)
        };
        Some(Self {
            store: Store::from_env(&config, &data),
            settings_path: settings_path(&config),
            records: records_path(&data),
            proxy_port: std::env::var(PROXY_PORT_VAR).ok(),
            project_dir: path(PROJECT_VAR),
            current_dir: std::env::current_dir().ok(),
            home: path(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
        })
    }
}

/// The providers that can take a task: the one with the name or id `wanted`, else all with
/// delegation on. The list is not empty.
fn allowed<'a>(
    file: &'a ProviderFile,
    wanted: Option<&str>,
) -> Result<Vec<&'a Provider>, DelegateError> {
    let on = file.providers.iter().filter(|p| p.delegate);
    let Some(wanted) = wanted else {
        let on: Vec<_> = on.collect();
        return if on.is_empty() {
            Err(DelegateError::Off)
        } else {
            Ok(on)
        };
    };
    let named = |p: &&Provider| p.id == wanted || p.name == wanted;
    let found: Vec<_> = on.filter(named).collect();
    if !found.is_empty() {
        return Ok(found);
    }
    match file.providers.iter().find(named) {
        Some(provider) => Err(DelegateError::OffFor(provider.name.clone())),
        None => Err(DelegateError::NoProvider),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
