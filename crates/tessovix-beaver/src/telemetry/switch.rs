//! The switch of the usage report: the setting, and the variables that keep it off.

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

/// `0` in this variable turns the report off.
const BEAVER_VAR: &str = "BEAVER_TELEMETRY";
/// A value other than empty or `0` turns the report off (the Do Not Track convention).
const DO_NOT_TRACK_VAR: &str = "DO_NOT_TRACK";
/// Any value that is not empty turns the report off: a CI run is not a person.
const CI_VAR: &str = "CI";

/// The version of the question that Beaver asks. Raise it when the fields that are sent change:
/// Beaver then asks again, also a user who said no.
pub const QUESTION_VERSION: u32 = 1;

/// The answer of the user to the question about the usage report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    /// The user did not answer yet. Nothing is sent.
    #[default]
    Unset,
    /// The user agreed.
    Yes,
    /// The user refused.
    No,
}

/// The `telemetry` part of the settings file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct TelemetrySettings {
    /// The answer of the user. The default is `unset`.
    pub answer: Answer,
    /// The version of the question that the user answered. `0` if the user did not answer.
    pub question_version: u32,
}

impl Default for TelemetrySettings {
    fn default() -> Self {
        Self {
            answer: Answer::Unset,
            question_version: 0,
        }
    }
}

impl TelemetrySettings {
    /// Records an answer to the current question.
    pub fn answer_now(&mut self, answer: Answer) {
        self.answer = answer;
        self.question_version = QUESTION_VERSION;
    }

    /// True if Beaver must ask: no answer yet, or the answer is for an old question.
    pub fn needs_question(&self) -> bool {
        self.answer == Answer::Unset || self.question_version != QUESTION_VERSION
    }
}

/// The file format. It also reads the keys of the first version (`enabled`, `notice_shown`).
/// Unknown keys and values that are not valid fail.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    #[serde(default)]
    answer: Answer,
    #[serde(default)]
    question_version: u32,
    /// Old key. A `true` was a default, never an answer: it maps to `unset`.
    #[serde(default)]
    enabled: Option<bool>,
    /// Old key. It has no use now.
    #[serde(default)]
    #[allow(dead_code, reason = "read only to accept the old file")]
    notice_shown: bool,
}

impl From<Stored> for TelemetrySettings {
    fn from(stored: Stored) -> Self {
        let mut settings = Self {
            answer: stored.answer,
            question_version: stored.question_version,
        };
        if settings.answer == Answer::Unset && stored.enabled == Some(false) {
            settings.answer_now(Answer::No);
        }
        settings
    }
}

/// Why the report is on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The user did not answer yet.
    NotAsked,
    /// The answer is for an old question: Beaver asks again.
    OldQuestion,
    /// The answer is no.
    SettingOff,
    /// `BEAVER_TELEMETRY=0`.
    BeaverVariable,
    /// `DO_NOT_TRACK` has a value other than empty or `0`.
    DoNotTrack,
    /// `CI` has a value.
    Ci,
    /// The answer is yes, and nothing turns it off.
    SettingOn,
}

impl Reason {
    /// True for the reason that keeps the report on.
    pub fn is_enabled(self) -> bool {
        self == Self::SettingOn
    }

    /// True for the reasons that mean the user must answer.
    pub fn is_unanswered(self) -> bool {
        matches!(self, Self::NotAsked | Self::OldQuestion)
    }

    /// A short text for the user.
    pub fn describe(self) -> &'static str {
        match self {
            Self::NotAsked => "you did not answer yet",
            Self::OldQuestion => "the question changed since your answer, so Beaver asks again",
            Self::SettingOff => "your answer is no",
            Self::BeaverVariable => "BEAVER_TELEMETRY=0 is set",
            Self::DoNotTrack => "DO_NOT_TRACK is set",
            Self::Ci => "CI is set",
            Self::SettingOn => "your answer is yes, and no variable turns it off",
        }
    }
}

fn set(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    env(name).filter(|value| !value.is_empty())
}

/// The state of the report, and why. `env` reads one environment variable.
pub fn reason(settings: &Settings, env: &dyn Fn(&str) -> Option<String>) -> Reason {
    let telemetry = &settings.telemetry;
    if telemetry.answer == Answer::Unset {
        return Reason::NotAsked;
    }
    if telemetry.question_version != QUESTION_VERSION {
        return Reason::OldQuestion;
    }
    if telemetry.answer == Answer::No {
        return Reason::SettingOff;
    }
    env_reason(env).unwrap_or(Reason::SettingOn)
}

/// The variable that keeps the report off, if one is set. The variable wins over any answer.
fn env_reason(env: &dyn Fn(&str) -> Option<String>) -> Option<Reason> {
    if set(env, BEAVER_VAR).as_deref() == Some("0") {
        return Some(Reason::BeaverVariable);
    }
    if set(env, DO_NOT_TRACK_VAR).is_some_and(|value| value != "0") {
        return Some(Reason::DoNotTrack);
    }
    set(env, CI_VAR).map(|_| Reason::Ci)
}

/// True if a variable keeps the report off. Beaver does not ask the question then.
pub fn env_keeps_off(env: &dyn Fn(&str) -> Option<String>) -> bool {
    env_reason(env).is_some()
}

/// True if the report is on: the answer is yes for the current question, and no variable turns
/// it off.
pub fn effective_enabled(settings: &Settings, env: &dyn Fn(&str) -> Option<String>) -> bool {
    reason(settings, env).is_enabled()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keeps_off(pairs: &[(&str, &str)]) -> bool {
        let env = |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        };
        env_keeps_off(&env)
    }

    #[test]
    fn a_variable_that_keeps_the_report_off_stops_the_question() {
        assert!(keeps_off(&[("BEAVER_TELEMETRY", "0")]));
        assert!(keeps_off(&[("DO_NOT_TRACK", "1")]));
        assert!(keeps_off(&[("CI", "true")]));
    }

    #[test]
    fn a_variable_that_does_not_keep_it_off_leaves_the_question() {
        assert!(!keeps_off(&[]));
        assert!(!keeps_off(&[("DO_NOT_TRACK", "0")]));
        assert!(!keeps_off(&[("DO_NOT_TRACK", "")]));
        assert!(!keeps_off(&[("CI", "")]));
        assert!(!keeps_off(&[("BEAVER_TELEMETRY", "1")]));
    }
}
