//! The commands `beaver telemetry ...` and the question of the first start.

use std::io::{self, BufRead, IsTerminal};
use std::path::Path;

use anyhow::{Context, Result};

use super::{load_settings, page_source, settings_file};
use crate::paths::data_dir;
use crate::settings::Settings;
use crate::telemetry::{self, Answer, Inputs, ask_if_due, reason};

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

/// `telemetry status`: on, off, or not asked yet, and why.
pub fn status() -> Result<String> {
    let settings = load_settings(&settings_file()?)?;
    Ok(describe(&settings))
}

fn describe(settings: &Settings) -> String {
    let why = reason(settings, &env);
    if why.is_unanswered() {
        return format!(
            "The usage report: not asked yet ({}). Nothing is sent.",
            why.describe()
        );
    }
    let state = if why.is_enabled() { "on" } else { "off" };
    format!("The usage report is {state}: {}.", why.describe())
}

/// `telemetry on` and `telemetry off`: writes the answer.
pub fn set(on: bool) -> Result<String> {
    let path = settings_file()?;
    let mut settings = load_settings(&path)?;
    settings
        .telemetry
        .answer_now(if on { Answer::Yes } else { Answer::No });
    settings.save(&path).context("cannot save the settings")?;
    Ok(describe(&settings))
}

/// Asks the question of the first start on the terminal. With no terminal it does nothing. A
/// settings file that Beaver cannot use gives no question: the start fails or reports that
/// problem.
pub fn ask_first_start(path: &Path) {
    // A variable that keeps the report off is an answer already: Beaver does not ask.
    if telemetry::env_keeps_off(&|name| std::env::var(name).ok()) {
        return;
    }
    let is_terminal = io::stdin().is_terminal() && io::stderr().is_terminal();
    ask_to(
        path,
        is_terminal,
        &mut io::stdin().lock(),
        &mut io::stderr(),
    );
}

fn ask_to(path: &Path, is_terminal: bool, input: &mut dyn BufRead, out: &mut dyn io::Write) {
    let Ok(mut settings) = Settings::load(path) else {
        return;
    };
    match ask_if_due(&mut settings, is_terminal, input, out) {
        Ok(true) => {
            if let Err(e) = settings.save(path) {
                tracing::warn!(error = %e, "cannot save the answer about the usage report");
            }
        }
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "cannot ask about the usage report"),
    }
}
