//! The commands `beaver nudge ...` and `beaver hook context-nudge`.

use anyhow::{Context, Result};

use super::{load_settings, settings_file};
use crate::meter;
use crate::nudge::{self, Host, Why, enabled_why};
use crate::paths::data_dir;
use crate::settings::Settings;

#[cfg(test)]
mod tests;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// `hook context-nudge`: reads the hook input on standard input. The result is the text for
/// standard output, or `None`. It never fails: a failed hook shows an error to the user.
pub fn hook() -> Option<String> {
    let now_ms = u64::try_from(jiff::Timestamp::now().as_millisecond()).ok()?;
    let host = Host {
        roots: meter::default_dirs(),
        settings_file: settings_file().ok(),
        data_dir: data_dir(),
        now_ms,
        env: &env,
        refresh: &nudge::spawn_refresh,
    };
    nudge::run(std::io::stdin(), &host)
}

/// `nudge status`: on or off, and why.
pub fn status() -> Result<String> {
    let settings = load_settings(&settings_file()?)?;
    Ok(describe(&settings, &env))
}

fn describe(settings: &Settings, env: &dyn Fn(&str) -> Option<String>) -> String {
    let (enabled, why) = enabled_why(settings.nudge.enabled, env);
    let state = if enabled { "on" } else { "off" };
    let source = match why {
        Why::Variable => format!("the variable {} says so", nudge::NUDGE_VAR),
        Why::Settings => "your setting".to_owned(),
    };
    format!("The context notice is {state}: {source}.")
}

/// `nudge on` and `nudge off`: writes the setting.
pub fn set(on: bool) -> Result<String> {
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings.nudge.enabled = on;
    settings.save(&path).context("cannot save the settings")?;
    Ok(describe(&settings, &env))
}
