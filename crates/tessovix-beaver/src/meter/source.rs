//! Where the meter reads and which prices it uses. The command line and the web page share it.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use clap::ValueEnum as _;

use super::compare;
use super::files::scan_with;
use super::{
    Breakdown, Compare, CompareError, Filter, LogFormat, Summary, breakdown, history, hours, scan,
    startup, summarize,
};
use crate::price::Prices;

#[cfg(test)]
mod tests;

const DAY_MS: u64 = 86_400_000;
/// The period of a save of the hours: the longest period of the web page.
const SAVE_DAYS: u32 = 3650;

/// The log directories, their format and the price table of a meter run.
#[derive(Debug)]
pub struct Source {
    dirs: Vec<PathBuf>,
    prices: Prices,
    format: LogFormat,
    /// The saved hours file. `None`: the report does not read or write it.
    history: Option<PathBuf>,
    /// The home directory to read the MCP server names from. `None`: the report has no such list.
    mcp_home: Option<PathBuf>,
}

impl Source {
    /// A source that reads the Claude Code logs in `dirs` and uses `prices`.
    pub fn new(dirs: Vec<PathBuf>, prices: Prices) -> Self {
        Self {
            dirs,
            prices,
            format: LogFormat::default(),
            history: None,
            mcp_home: None,
        }
    }

    /// The same source for logs of a different format.
    pub fn with_format(mut self, format: LogFormat) -> Self {
        self.format = format;
        self
    }

    /// The same source that saves its hours in `file` and reads the saved hours. Use it only for
    /// the default log locations: the logs of a different directory must not mix with them.
    pub fn with_history(mut self, file: PathBuf) -> Self {
        self.history = Some(file);
        self
    }

    /// The same source that lists the MCP servers in the configuration of Claude Code under
    /// `home` with no call in the period. Beaver reads the server names only. Use it only for the
    /// default log locations.
    pub fn with_mcp_home(mut self, home: PathBuf) -> Self {
        self.mcp_home = Some(home);
        self
    }

    /// Reads the logs and computes the report of the last `days` days.
    ///
    /// A report with a project filter does not use the saved hours, which have no project.
    /// Fails if no directory can be read, or if the system clock is before 1970.
    pub fn report(&self, days: u32, project: Option<String>) -> io::Result<Summary> {
        let since_ms = since_ms(days)?;
        let history = self.history.as_deref().filter(|_| project.is_none());
        let filter = Filter { since_ms, project };
        let records = scan(&self.dirs, filter, self.format)?;
        let mut summary = summarize(&records, &self.prices);
        if let Some(home) = self
            .mcp_home
            .as_deref()
            .filter(|_| self.format == LogFormat::ClaudeCode)
        {
            summary.unused_mcp = startup::unused_mcp(&records, home, &startup::read_file);
        }
        if let Some(file) = history {
            let scanned = hours::of_records(&records, &self.prices);
            let agent = self.format.name();
            history::add_to(&mut summary, file, agent, &scanned, since_ms);
        }
        Ok(summary)
    }

    /// Reads all logs and compares the sessions before and after the date `since`
    /// (`YYYY-MM-DD`, 00:00 UTC). It does not use the saved hours.
    ///
    /// Fails if the date is not valid, or if no directory can be read.
    pub fn compare(&self, since: &str) -> Result<Compare, CompareError> {
        let records = scan(&self.dirs, Filter::default(), self.format)
            .map_err(|e| CompareError::Read(e.kind()))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        compare::run(&records, &self.prices, since, now)
    }

    /// Reads the logs and computes the cost breakdown of the last `days` days. It does not use
    /// the saved hours.
    ///
    /// Fails if no directory can be read, or if the system clock is before 1970.
    pub fn breakdown(&self, days: u32, project: Option<String>) -> io::Result<Breakdown> {
        let filter = Filter {
            since_ms: since_ms(days)?,
            project,
        };
        let records = scan_with(&self.dirs, filter, self.format, true)?;
        Ok(breakdown(&records, &self.prices))
    }
}

/// The start of the last `days` days, in Unix milliseconds.
fn since_ms(days: u32) -> io::Result<u64> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let now_ms = u64::try_from(now.as_millis()).map_err(io::Error::other)?;
    Ok(now_ms.saturating_sub(u64::from(days) * DAY_MS))
}

/// Reads the logs of each agent that has a default log location, and saves their hours in the
/// data directory. A failure goes to the program log, with no content.
pub fn save_history(data_dir: &Path) {
    save_history_of(data_dir, LogFormat::default_dirs);
}

fn save_history_of(data_dir: &Path, locations: impl Fn(LogFormat) -> Vec<PathBuf>) {
    let prices = Prices::load(data_dir);
    let file = history::history_path(data_dir);
    for &format in LogFormat::value_variants() {
        let dirs = locations(format);
        if !dirs.iter().any(|dir| dir.exists()) {
            continue;
        }
        let agent = format.name();
        let records = since_ms(SAVE_DAYS).and_then(|since_ms| {
            let filter = Filter {
                since_ms,
                project: None,
            };
            scan(&dirs, filter, format)
        });
        match records {
            Ok(records) => {
                let scanned = hours::of_records(&records, &prices);
                if let Some(note) = history::save(&file, agent, &scanned) {
                    tracing::warn!(agent, "{note}");
                }
            }
            // The text of an error can name a path, so only its kind goes to the log.
            Err(e) => tracing::warn!(agent, error = %e.kind(), "cannot read the session logs"),
        }
    }
}
