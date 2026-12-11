//! The commands `beaver telemetry ...` and the question of the first start.

use std::io::{self, BufRead, IsTerminal};
use std::path::Path;
use std::time::Duration;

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

/// The mode of the effort saver. A settings file that Beaver cannot read gives the default.
fn effort_mode() -> crate::saver::EffortMode {
    settings_file()
        .ok()
        .and_then(|path| Settings::load(&path).ok())
        .unwrap_or_default()
        .saver
        .effort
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
        effort_mode: effort_mode(),
    })
}

/// The wait between the start and the one try to send the report.
const REPORT_DELAY: Duration = Duration::from_secs(60);

/// Starts one background task that tries to send the report once, after `REPORT_DELAY`. With no
/// server set, it starts nothing. Call it in a Tokio runtime. The task never blocks the proxy: the
/// work that reads files runs on a blocking thread. The task ends when the process ends.
pub fn spawn_report() -> Option<tokio::task::JoinHandle<()>> {
    spawn_report_to(telemetry::ENDPOINT, REPORT_DELAY)
}

fn spawn_report_to(
    endpoint: Option<&'static str>,
    delay: Duration,
) -> Option<tokio::task::JoinHandle<()>> {
    let endpoint = endpoint?;
    Some(tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        telemetry::send_due(Some(endpoint), prepare_report, &telemetry::HttpTransport).await;
    }))
}

/// The check and the body of the report. It runs on a blocking thread. A settings file that
/// Beaver cannot use, or no data directory, gives no report.
fn prepare_report() -> Option<telemetry::Plan> {
    let settings = Settings::load(&settings_file().ok()?).ok()?;
    let data = data_dir()?;
    telemetry::prepare(
        &settings,
        &env,
        &data,
        jiff::Timestamp::now().as_second(),
        || telemetry::body(&next_payload()),
    )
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
