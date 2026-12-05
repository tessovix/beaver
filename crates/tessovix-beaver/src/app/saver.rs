//! The command `beaver saver effort off|shadow`.

use anyhow::{Context, Result};

use super::{load_settings, settings_file};
use crate::saver::EffortMode;

/// `saver effort <mode>`: writes the mode of the effort saver. The mode `on` is refused.
pub fn set_effort(mode: &str) -> Result<String> {
    let mode = EffortMode::parse(mode)?;
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings.saver.effort = mode;
    settings.save(&path).context("cannot save the settings")?;
    Ok(format!("The effort saver is {}.", mode.name()))
}
