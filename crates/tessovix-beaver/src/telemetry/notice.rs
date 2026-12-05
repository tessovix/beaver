//! The notice of the first start.

use std::io::{self, Write};

use super::switch::effective_enabled;
use crate::settings::Settings;

/// The notice. It is the same sentence as on the settings page, then the three ways to see or
/// turn off the report.
fn text() -> String {
    format!(
        "{}\nSee the next report: beaver telemetry show\nTurn it off: beaver telemetry off, or \
         set BEAVER_TELEMETRY=0\n",
        super::SUMMARY
    )
}

/// Writes the notice to `out` if the report is on and the notice was not shown. Then it sets
/// `notice_shown`. Returns true if the caller must save the settings.
pub fn notice_if_due(
    settings: &mut Settings,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> io::Result<bool> {
    if settings.telemetry.notice_shown || !effective_enabled(settings, env) {
        return Ok(false);
    }
    out.write_all(text().as_bytes())?;
    settings.telemetry.notice_shown = true;
    Ok(true)
}
