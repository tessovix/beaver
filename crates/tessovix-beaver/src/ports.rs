//! Which port a command uses: the command line, then the environment, then the settings file.
//! The settings give the default when there is no file.

use serde::Serialize;

#[cfg(test)]
mod tests;

/// Environment variable of the proxy port.
pub const PROXY_PORT_VAR: &str = "BEAVER_PORT";
/// Environment variable of the port of the web page.
pub const UI_PORT_VAR: &str = "BEAVER_UI_PORT";
/// The lowest port that a user can set.
pub const MIN_PORT: u16 = 1024;

/// What sets a port in place of the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The command line.
    Flag,
    /// An environment variable.
    Environment,
}

/// A port that replaces the saved port for one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Override {
    /// The port.
    pub port: u16,
    /// What sets it.
    pub source: Source,
}

/// A port variable that is not valid.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} must be a port from 1024 to 65535")]
pub struct PortError(&'static str);

/// The override of one port: `flag`, else the value `env` of the variable `var`. An empty value
/// counts as no value.
pub fn override_of(
    flag: Option<u16>,
    var: &'static str,
    env: Option<String>,
) -> Result<Option<Override>, PortError> {
    if let Some(port) = flag {
        let source = Source::Flag;
        return Ok(Some(Override { port, source }));
    }
    let Some(text) = env.filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    match text.parse() {
        Ok(port) if port >= MIN_PORT => Ok(Some(Override {
            port,
            source: Source::Environment,
        })),
        _ => Err(PortError(var)),
    }
}

/// The port that a run uses: the override, else the saved port.
pub fn effective(over: Option<Override>, saved: u16) -> u16 {
    over.map_or(saved, |over| over.port)
}

/// Listen address of a port on this machine.
pub fn local_listen(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

/// URL of a port on this machine.
pub fn local_url(port: u16) -> String {
    format!("http://{}", local_listen(port))
}
