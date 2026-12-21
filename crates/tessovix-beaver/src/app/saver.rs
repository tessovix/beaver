//! The command `beaver saver effort off|shadow|ab`.

use anyhow::{Context, Result};

use super::{load_settings, settings_file};
use crate::paths::data_dir;
use crate::route::{RouteMode, read_route, route_path};
use crate::saver::{EffortMode, PLAN_TEXT};

/// `saver effort <mode>`: writes the mode of the effort saver. The mode `on` is refused.
pub fn set_effort(mode: &str) -> Result<String> {
    let mode = EffortMode::parse(mode)?;
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings.saver.effort = mode;
    settings.save(&path).context("cannot save the settings")?;
    if mode == EffortMode::Ab {
        return Ok(PLAN_TEXT.to_owned());
    }
    Ok(format!("The effort saver is {}.", mode.name()))
}

/// `saver route <mode>`: writes the mode of the subagent route. The mode `on` needs enough
/// shadow records.
pub fn set_route(mode: &str) -> Result<String> {
    let mode = RouteMode::parse(mode)?;
    if mode == RouteMode::On {
        let records = data_dir().map_or(0, |dir| read_route(&route_path(&dir)).len());
        mode.check_gate(records)?;
    }
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings.saver.route = mode;
    settings.save(&path).context("cannot save the settings")?;
    Ok(format!("The subagent route is {}.", mode.name()))
}
