//! The subagent route in shadow mode: for each `Agent` tool call, Beaver records the model that it
//! would pick for the subagent. It never changes the call. A record holds no task text, no prompt
//! text, and no path.

mod advice;
mod classify;
mod event;
mod hook;
mod kind;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_classify;
#[cfg(test)]
mod tests_on;
#[cfg(test)]
mod tests_table;

use serde::{Deserialize, Serialize};

pub use advice::advise;
pub use classify::{Advice, TaskKind};
pub use event::{
    MAX_ROUTE_BYTES, RouteEvent, SubagentSummary, agent_name, append_route, read_route, route_path,
    summarize_route,
};
pub use hook::{Host, ROUTE_VAR, run};
pub use kind::{PROMPT_HEAD_CHARS, TaskInput, classify};

/// The fewest records in the shadow file that `on` needs.
pub const MIN_SHADOW_RECORDS: usize = 30;

/// The mode of the subagent route.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RouteMode {
    /// The hook keeps no record.
    Off,
    /// The hook keeps a record of the advice, and changes nothing.
    #[default]
    Shadow,
    /// The hook keeps a record, and sets the model of the call to the advice.
    On,
}

/// Why a mode is not accepted.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum RouteModeError {
    /// The shadow file has too few records for `on`.
    #[error("on needs at least {MIN_SHADOW_RECORDS} shadow records, and {found} exist")]
    TooFewRecords {
        /// The count of records now.
        found: usize,
    },
    /// The name is not a mode.
    #[error("the mode must be off, shadow, or on")]
    Unknown,
}

impl RouteMode {
    /// The mode of a command argument.
    pub fn parse(text: &str) -> Result<Self, RouteModeError> {
        match text {
            "off" => Ok(Self::Off),
            "shadow" => Ok(Self::Shadow),
            "on" => Ok(Self::On),
            _ => Err(RouteModeError::Unknown),
        }
    }

    /// The mode that is allowed with `records` records in the shadow file. The mode `on` needs
    /// at least `MIN_SHADOW_RECORDS`.
    pub fn check_gate(self, records: usize) -> Result<Self, RouteModeError> {
        if self == Self::On && records < MIN_SHADOW_RECORDS {
            return Err(RouteModeError::TooFewRecords { found: records });
        }
        Ok(self)
    }

    /// The name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Shadow => "shadow",
            Self::On => "on",
        }
    }
}
