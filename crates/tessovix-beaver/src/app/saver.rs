//! The commands `beaver saver effort` and `beaver saver route`.

use anyhow::{Context, Result};

use super::{load_settings, settings_file};
use crate::route::RouteMode;
use crate::saver::{EffortMode, PLAN_TEXT};

const ON_TEXT: &str = "The effort saver is on.\n\
Every session sees the effort advice, once per session. Beaver keeps a record of each advice.\n\
The advice says to try a lower effort when the numbers show that the lower level costs less \
with no more rework.\n\
To stop, run: beaver saver effort off";

/// `saver effort <mode>`: writes the mode, or shows the current mode with `status`.
pub fn set_effort(mode: &str) -> Result<String> {
    if mode == "status" {
        let path = settings_file()?;
        let settings = load_settings(&path)?;
        return Ok(format!("The effort saver is {}.", settings.saver.effort.name()));
    }
    let mode = EffortMode::parse(mode)?;
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings.saver.effort = mode;
    settings.save(&path).context("cannot save the settings")?;
    if mode == EffortMode::Ab {
        return Ok(PLAN_TEXT.to_owned());
    }
    if mode == EffortMode::On {
        return Ok(ON_TEXT.to_owned());
    }
    Ok(format!("The effort saver is {}.", mode.name()))
}

const ROUTE_ON_TEXT: &str = "The subagent route is on.\n\
Beaver picks the model for each subagent call:\n\
- Search, summary, rename, docs: haiku\n\
- Test: sonnet\n\
- Review, design, other: keep the main model\n\
- A call that sets an explicit model keeps it.\n\
Beaver keeps a record of each decision.\n\
To stop, run: beaver saver route off";

/// `saver route <mode>`: writes the mode, or shows the current mode with `status`.
pub fn set_route(mode: &str) -> Result<String> {
    if mode == "status" {
        let path = settings_file()?;
        let settings = load_settings(&path)?;
        return Ok(format!("The subagent route is {}.", settings.saver.route.name()));
    }
    let mode = RouteMode::parse(mode)?;
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings.saver.route = mode;
    settings.save(&path).context("cannot save the settings")?;
    if mode == RouteMode::On {
        return Ok(ROUTE_ON_TEXT.to_owned());
    }
    Ok(format!("The subagent route is {}.", mode.name()))
}
