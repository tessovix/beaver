//! The switch of the effort saver in the settings file.

use serde::{Deserialize, Serialize};

/// The mode of the effort saver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffortMode {
    /// The hook computes no advice and keeps no record.
    Off,
    /// The hook keeps a record of the advice, and shows nothing.
    #[default]
    Shadow,
}

/// Why a mode name is not accepted.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ModeError {
    /// The mode `on` is not built.
    #[error("on needs an A/B result: use off or shadow")]
    OnNotBuilt,
    /// The name is not a mode.
    #[error("the mode must be off or shadow")]
    Unknown,
}

impl EffortMode {
    /// The mode of a command argument.
    pub fn parse(text: &str) -> Result<Self, ModeError> {
        match text {
            "off" => Ok(Self::Off),
            "shadow" => Ok(Self::Shadow),
            "on" => Err(ModeError::OnNotBuilt),
            _ => Err(ModeError::Unknown),
        }
    }

    /// The name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Shadow => "shadow",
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
}
