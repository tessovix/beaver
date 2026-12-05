//! The commands `beaver telemetry ...` and the notice of the first start.

use std::io;
use std::path::Path;

use anyhow::{Context, Result};

use super::{load_settings, page_source, settings_file};
use crate::paths::data_dir;
use crate::settings::Settings;
use crate::telemetry::{self, Inputs, notice_if_due, reason};

#[cfg(test)]
mod tests;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The next payload, as it is now. It reads local files only.
fn next_payload() -> telemetry::Payload {
    let home = crate::meter::home_dir();
    let data = data_dir();
    telemetry::collect(&Inputs {
        source: &page_source(),
        home: home.as_deref(),
        data: data.as_deref(),
        unix_seconds: jiff::Timestamp::now().as_second(),
    })
}

/// `telemetry show`: the next payload in full, then the line about the server.
pub fn show() -> Result<String> {
    let json = serde_json::to_string_pretty(&next_payload()).context("cannot print the payload")?;
    Ok(format!("{json}\n{}", telemetry::send_note()))
}

/// `telemetry status`: on or off, and why.
pub fn status() -> Result<String> {
    let settings = load_settings(&settings_file()?)?;
    let why = reason(&settings, &env);
    let state = if why.is_enabled() { "on" } else { "off" };
    Ok(format!("The usage report is {state}: {}.", why.describe()))
}

/// `telemetry on` and `telemetry off`: writes the setting.
pub fn set(on: bool) -> Result<String> {
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings.telemetry.enabled = on;
    settings.save(&path).context("cannot save the settings")?;
    Ok(status_after_set(&settings, on))
}

fn status_after_set(settings: &Settings, on: bool) -> String {
    let word = if on { "on" } else { "off" };
    let why = reason(settings, &env);
    if on && !why.is_enabled() {
        return format!(
            "The setting is on, but the report stays off: {}.",
            why.describe()
        );
    }
    format!("The setting is {word}.")
}

/// Prints the notice of the first start to standard error, once. A settings file that Beaver
/// cannot use gives no notice: the start fails or reports that problem.
pub fn announce(path: &Path) {
    announce_to(path, &env, &mut io::stderr());
}

fn announce_to(path: &Path, env: &dyn Fn(&str) -> Option<String>, out: &mut dyn io::Write) {
    let Ok(mut settings) = Settings::load(path) else {
        return;
    };
    match notice_if_due(&mut settings, env, out) {
        Ok(true) => {
            if let Err(e) = settings.save(path) {
                tracing::warn!(error = %e, "cannot save that the notice was shown");
            }
        }
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "cannot print the usage report notice"),
    }
}
