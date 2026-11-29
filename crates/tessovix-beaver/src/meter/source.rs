//! Where the meter reads and which prices it uses. The command line and the web page share it.

use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Filter, Summary, scan, summarize};
use crate::price::Prices;

const DAY_MS: u64 = 86_400_000;

/// The log directories and the price table of a meter run.
#[derive(Debug)]
pub struct Source {
    dirs: Vec<PathBuf>,
    prices: Prices,
}

impl Source {
    /// A source that reads `dirs` and uses `prices`.
    pub fn new(dirs: Vec<PathBuf>, prices: Prices) -> Self {
        Self { dirs, prices }
    }

    /// Reads the logs and computes the report of the last `days` days.
    ///
    /// Fails if no directory can be read, or if the system clock is before 1970.
    pub fn report(&self, days: u32, project: Option<String>) -> io::Result<Summary> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let now_ms = u64::try_from(now.as_millis()).map_err(io::Error::other)?;
        let filter = Filter {
            since_ms: now_ms.saturating_sub(u64::from(days) * DAY_MS),
            project,
        };
        let records = scan(&self.dirs, filter)?;
        Ok(summarize(&records, &self.prices))
    }
}
