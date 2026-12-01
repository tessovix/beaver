//! `delegations.jsonl` in the data directory: one line for each delegated request, and one line
//! for each pass or fail. No line holds a task, a path, or reply text. Each function does
//! blocking I/O.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::DelegateError;

#[cfg(test)]
mod tests;

const FILE_NAME: &str = "delegations.jsonl";
const OK: &str = "ok";
const ERROR: &str = "error";
const CANCELLED: &str = "cancelled";

/// Location of the records inside the data directory `dir`.
pub fn records_path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// One delegated request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Call {
    pub(super) id: String,
    pub(super) time_ms: u64,
    pub(super) provider: String,
    pub(super) model: String,
    pub(super) files: u64,
    /// The size of the files.
    pub(super) bytes: u64,
    pub(super) input_tokens: Option<u64>,
    pub(super) output_tokens: Option<u64>,
    pub(super) cost_usd: Option<f64>,
    pub(super) duration_ms: u64,
    /// `ok` or `error`.
    pub(super) status: String,
    /// The kind of the error.
    pub(super) error: Option<String>,
}

/// The pass or fail of one delegated task.
#[derive(Debug, Serialize, Deserialize)]
struct Verdict {
    id: String,
    passed: bool,
    time_ms: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Verdict(Verdict),
    Call(Call),
}

/// Appends one line. Only the user can read a new file (Unix).
fn append<T: Serialize>(path: &Path, line: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = serde_json::to_string(line).map_err(io::Error::other)?;
    text.push('\n');
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    // One write, so that the lines of two processes do not mix.
    options.open(path)?.write_all(text.as_bytes())
}

/// Calls `each` for each good line. A missing file has no line.
fn read_lines(path: &Path, mut each: impl FnMut(Line)) -> io::Result<()> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for line in BufReader::new(file).split(b'\n') {
        if let Ok(line) = serde_json::from_slice(&line?) {
            each(line);
        }
    }
    Ok(())
}

/// Records the pass or fail of the delegated task `id`.
pub(super) fn set_result(
    path: &Path,
    id: &str,
    passed: bool,
    now_ms: u64,
) -> Result<(), DelegateError> {
    let mut known = false;
    read_lines(path, |line| {
        known |= matches!(&line, Line::Call(call) if call.id == id);
    })
    .map_err(DelegateError::Records)?;
    if !known {
        return Err(DelegateError::UnknownId);
    }
    let verdict = Verdict {
        id: id.to_owned(),
        passed,
        time_ms: now_ms,
    };
    append(path, &verdict).map_err(DelegateError::Records)
}

/// The totals of all records.
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    /// Delegated requests.
    pub calls: u64,
    /// Requests that gave no reply.
    pub errors: u64,
    /// Tasks with the result "passed".
    pub passed: u64,
    /// Tasks with the result "failed".
    pub failed: u64,
    /// Good requests with no result.
    pub no_result: u64,
    /// Prompt tokens.
    pub input_tokens: u64,
    /// Reply tokens.
    pub output_tokens: u64,
    /// The sum of the known costs in USD.
    pub cost: f64,
    /// Requests with no known cost.
    pub unknown_cost: u64,
    /// The time of all requests.
    pub duration_ms: u64,
}

/// Reads the records. A line that is not valid does not count.
pub fn summary(path: &Path) -> io::Result<Summary> {
    let mut sum = Summary::default();
    // The ids of the good calls that have no result.
    let mut open = BTreeMap::new();
    // The last result of each task counts.
    let mut results = BTreeMap::new();
    read_lines(path, |line| match line {
        Line::Verdict(verdict) => {
            results.insert(verdict.id, verdict.passed);
        }
        Line::Call(call) => {
            sum.calls += 1;
            if call.status == OK {
                open.insert(call.id, ());
            } else {
                sum.errors += 1;
            }
            let add = |total: &mut u64, n: u64| *total = total.saturating_add(n);
            add(&mut sum.input_tokens, call.input_tokens.unwrap_or(0));
            add(&mut sum.output_tokens, call.output_tokens.unwrap_or(0));
            add(&mut sum.duration_ms, call.duration_ms);
            match call.cost_usd {
                Some(cost) => sum.cost += cost,
                None => sum.unknown_cost += 1,
            }
        }
    })?;
    sum.passed = results.values().filter(|passed| **passed).count() as u64;
    sum.failed = results.len() as u64 - sum.passed;
    let no_result = open.keys().filter(|id| !results.contains_key(*id));
    sum.no_result = no_result.count() as u64;
    Ok(sum)
}

impl Summary {
    /// The delegation section of the report.
    pub fn render(&self) -> String {
        let calls = if self.unknown_cost == 1 {
            "call"
        } else {
            "calls"
        };
        let mut text = String::from("\ndelegation:\n");
        let _ = writeln!(text, "  calls {}  errors {}", self.calls, self.errors);
        let _ = writeln!(
            text,
            "  passed {}  failed {}  no result {}",
            self.passed, self.failed, self.no_result
        );
        let _ = writeln!(
            text,
            "  tokens: input {}  output {}",
            self.input_tokens, self.output_tokens
        );
        let _ = writeln!(
            text,
            "  cost: ${:.4} ({} {calls} with unknown cost)",
            self.cost, self.unknown_cost
        );
        let _ = writeln!(text, "  minutes: {:.1}", self.duration_ms as f64 / 60_000.0);
        text
    }
}

/// A request that went out and has no record yet. If the work stops early, such as after a
/// cancel, the drop writes a record with an error.
pub(super) struct Pending {
    path: PathBuf,
    pub(super) call: Call,
    started: Instant,
    written: bool,
}

impl Pending {
    pub(super) fn new(path: PathBuf, call: Call) -> Self {
        Self {
            path,
            call,
            started: Instant::now(),
            written: false,
        }
    }

    /// The time since the start.
    pub(super) fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Writes the record. `error` is `None` for a good request.
    pub(super) fn finish(mut self, error: Option<String>, duration_ms: u64) {
        self.write(error, duration_ms);
    }

    fn write(&mut self, error: Option<String>, duration_ms: u64) {
        self.written = true;
        self.call.status = if error.is_some() { ERROR } else { OK }.to_owned();
        self.call.error = error;
        self.call.duration_ms = duration_ms;
        if let Err(error) = append(&self.path, &self.call) {
            tracing::warn!(%error, "cannot write the delegation record");
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if !self.written {
            self.write(Some(CANCELLED.to_owned()), self.elapsed_ms());
        }
    }
}
