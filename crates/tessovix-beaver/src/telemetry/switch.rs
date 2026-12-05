//! The switch of the usage report: the setting, and the variables that keep it off.

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

/// `0` in this variable turns the report off.
const BEAVER_VAR: &str = "BEAVER_TELEMETRY";
/// A value other than empty or `0` turns the report off (the Do Not Track convention).
const DO_NOT_TRACK_VAR: &str = "DO_NOT_TRACK";
/// Any value that is not empty turns the report off: a CI run is not a person.
const CI_VAR: &str = "CI";

/// The `telemetry` part of the settings file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TelemetrySettings {
    /// True: Beaver prepares the usage report. The default is true.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// True: the first-start notice was shown.
    #[serde(default)]
    pub notice_shown: bool,
}

impl Default for TelemetrySettings {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            notice_shown: false,
        }
    }
}

fn default_enabled() -> bool {
    true
}

/// Why the report is on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// `BEAVER_TELEMETRY=0`.
    BeaverVariable,
    /// `DO_NOT_TRACK` has a value other than empty or `0`.
    DoNotTrack,
    /// `CI` has a value.
    Ci,
    /// The setting `telemetry.enabled` is false.
    SettingOff,
    /// Nothing turns it off.
    SettingOn,
}

impl Reason {
    /// True for the reasons that keep the report on.
    pub fn is_enabled(self) -> bool {
        self == Self::SettingOn
    }

    /// A short text for the user.
    pub fn describe(self) -> &'static str {
        match self {
            Self::BeaverVariable => "BEAVER_TELEMETRY=0 is set",
            Self::DoNotTrack => "DO_NOT_TRACK is set",
            Self::Ci => "CI is set",
            Self::SettingOff => "the setting telemetry.enabled is false",
            Self::SettingOn => {
                "the setting telemetry.enabled is true, and no variable turns it off"
            }
        }
    }
}

fn set(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    env(name).filter(|value| !value.is_empty())
}

/// The state of the report, and why. `env` reads one environment variable.
pub fn reason(settings: &Settings, env: &dyn Fn(&str) -> Option<String>) -> Reason {
    if set(env, BEAVER_VAR).as_deref() == Some("0") {
        return Reason::BeaverVariable;
    }
    if set(env, DO_NOT_TRACK_VAR).is_some_and(|value| value != "0") {
        return Reason::DoNotTrack;
    }
    if set(env, CI_VAR).is_some() {
        return Reason::Ci;
    }
    if !settings.telemetry.enabled {
        return Reason::SettingOff;
    }
    Reason::SettingOn
}

/// True if the report is on: the setting is true, and no variable turns it off.
pub fn effective_enabled(settings: &Settings, env: &dyn Fn(&str) -> Option<String>) -> bool {
    reason(settings, env).is_enabled()
}
