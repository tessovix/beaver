//! The switch of the effort saver in the settings file.

use serde::{Deserialize, Serialize};

use crate::route::RouteMode;

/// The mode of the effort saver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffortMode {
    /// The hook computes no advice and keeps no record.
    Off,
    /// The hook keeps a record of the advice, and shows nothing.
    #[default]
    Shadow,
    /// An A/B test: the hook keeps a record, and shows one line to the half of the sessions.
    Ab,
    /// The hook shows the advice to every session, once per session.
    On,
}

/// Why a mode name is not accepted.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ModeError {
    /// The name is not a mode.
    #[error("the mode must be off, shadow, ab, or on")]
    Unknown,
}

impl EffortMode {
    /// True if the hook computes the advice and keeps a record of it.
    pub fn records(self) -> bool {
        self != Self::Off
    }

    /// The mode of a command argument.
    pub fn parse(text: &str) -> Result<Self, ModeError> {
        match text {
            "off" => Ok(Self::Off),
            "shadow" => Ok(Self::Shadow),
            "ab" => Ok(Self::Ab),
            "on" => Ok(Self::On),
            _ => Err(ModeError::Unknown),
        }
    }

    /// The name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Shadow => "shadow",
            Self::Ab => "ab",
            Self::On => "on",
        }
    }
}

/// The savers in the settings file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaverSettings {
    /// The mode of the effort saver.
    #[serde(default)]
    pub effort: EffortMode,
    /// The mode of the subagent route.
    #[serde(default)]
    pub route: RouteMode,
}
