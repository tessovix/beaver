//! The subagent route in shadow mode: for each `Agent` tool call, Beaver records the model that it
//! would pick for the subagent. It never changes the call. A record holds no task text, no prompt
//! text, and no path.

mod classify;
mod event;
mod hook;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

pub use classify::{Advice, TaskKind, advise, classify};
pub use event::{
    MAX_ROUTE_BYTES, RouteEvent, SubagentSummary, append_route, read_route, route_path,
    summarize_route,
};
pub use hook::{HookResult, Host, ROUTE_VAR, run};

/// The mode of the subagent route.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RouteMode {
    /// The hook keeps no record.
    Off,
    /// The hook keeps a record of the advice, and changes nothing.
    #[default]
    Shadow,
    /// The hook picks the model for each subagent and overrides the tool input.
    On,
}

/// Why a mode name is not accepted.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum RouteModeError {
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

    /// The name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Shadow => "shadow",
            Self::On => "on",
        }
    }
}
