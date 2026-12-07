//! The switch and the threshold of the notice: the settings file and two variables.

use serde::{Deserialize, Serialize};

/// The variable that turns the notice on (`1`) or off (`0`). It wins over the settings file.
pub const NUDGE_VAR: &str = "BEAVER_NUDGE";
/// The variable that sets the size of a big context, in tokens.
pub const TOKENS_VAR: &str = "BEAVER_NUDGE_TOKENS";
/// The size of a big context in tokens when no variable sets it.
pub const DEFAULT_THRESHOLD: u64 = 120_000;
const MIN_THRESHOLD: u64 = 20_000;
const MAX_THRESHOLD: u64 = 900_000;

/// The notice in the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NudgeSettings {
    /// True: the hook can show a notice.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

impl Default for NudgeSettings {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
        }
    }
}

fn default_enabled() -> bool {
    true
}

/// What decides if the hook shows a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// False: the hook shows nothing.
    pub enabled: bool,
    /// A context of this many tokens or more is big.
    pub threshold: u64,
}

/// Where the switch comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The variable `BEAVER_NUDGE`.
    Variable,
    /// The settings file, or the default.
    Settings,
}

/// The switch and its source. A value of the variable that is not `0` or `1` does not count.
pub fn enabled_why(setting: bool, env: &dyn Fn(&str) -> Option<String>) -> (bool, Why) {
    match env(NUDGE_VAR).as_deref().map(str::trim) {
        Some("0") => (false, Why::Variable),
        Some("1") => (true, Why::Variable),
        _ => (setting, Why::Settings),
    }
}

/// The switch alone. See [`enabled_why`].
pub fn enabled_by(setting: bool, env: &dyn Fn(&str) -> Option<String>) -> bool {
    enabled_why(setting, env).0
}

/// The config from the setting and the variables. A bad threshold gives the default.
pub fn config_of(setting: bool, env: &dyn Fn(&str) -> Option<String>) -> Config {
    let threshold = env(TOKENS_VAR)
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| (MIN_THRESHOLD..=MAX_THRESHOLD).contains(n))
        .unwrap_or(DEFAULT_THRESHOLD);
    Config {
        enabled: enabled_by(setting, env),
        threshold,
    }
}
