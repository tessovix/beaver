//! The saved hours: they stay after an agent deletes its logs. This module checks and merges
//! the data. [`file`] reads and writes it.
//!
//! The data holds counts, model names and seller ids only. It holds no session id, path,
//! working directory or content.

mod file;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::hours::{Hours, ModelHour, hour_row, requests, tokens};
use super::parse::clean_name;
use super::rows::{HourRow, Summary};

const FILE_NAME: &str = "hours.json";
const VERSION: u32 = 1;
/// Most hours of one agent. The oldest hours go first.
const MAX_HOURS: usize = 100_000;
/// Two costs that differ less than this part are the same cost.
const SAME_COST: f64 = 1e-9;
const READ_NOTE: &str = "Beaver cannot use the saved hours file (hours.json). It did not change \
     the file.";
const WRITE_NOTE: &str = "Beaver cannot save the hours file (hours.json). The history can be lost.";

/// The hours of each agent, by the name of the agent.
type Agents = BTreeMap<String, Hours>;

#[derive(Deserialize)]
struct SavedFile {
    version: u32,
    agents: Agents,
}

#[derive(Serialize)]
struct NewFile<'a> {
    version: u32,
    agents: &'a Agents,
}

/// The result of one merge.
#[derive(Debug)]
struct Merge {
    /// True if the saved data is not the same as before.
    changed: bool,
    /// Starts of the hours whose saved rows stay, because the scan has less or nothing.
    kept: BTreeSet<u64>,
}

/// Location of the saved hours in the data directory.
pub fn history_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

/// Saves the hours of a scan of `agent` in the file at `path`. Returns a note if Beaver cannot
/// read or write the file.
pub(super) fn save(path: &Path, agent: &str, scan: &Hours) -> Option<&'static str> {
    file::update(path, agent, scan).note
}

/// Saves the hours of a scan, and adds the saved hours of the period to `summary`.
pub(super) fn add_to(summary: &mut Summary, path: &Path, agent: &str, scan: &Hours, since_ms: u64) {
    let update = file::update(path, agent, scan);
    summary.history_note = update.note;
    if let Some((saved, merge)) = update.saved {
        let (rows, saved_only) = report_rows(scan, &saved, &merge.kept, since_ms);
        summary.hours = rows;
        summary.saved_only_requests = saved_only;
    }
}

/// The checked data of a file. `None`: not a file of this version.
fn parse(bytes: &[u8]) -> Option<Agents> {
    // The parse error can quote the file, so Beaver drops it.
    let file: SavedFile = serde_json::from_slice(bytes).ok()?;
    (file.version == VERSION).then(|| {
        file.agents
            .into_iter()
            .map(|(agent, hours)| (clean_name(Some(&agent)), checked(hours)))
            .collect()
    })
}

fn to_bytes(agents: &Agents) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&NewFile {
        version: VERSION,
        agents,
    })
}

/// The file can come from a different program: only whole hours and safe values stay.
fn checked(hours: Hours) -> Hours {
    let mut hours: Hours = hours
        .into_iter()
        .filter(|(start, _)| start % 3600 == 0)
        .map(|(start, rows)| {
            let rows = rows.into_iter().filter(|r| r.requests > 0);
            (start, rows.map(checked_row).collect::<Vec<_>>())
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    trim(&mut hours);
    hours
}

fn checked_row(row: ModelHour) -> ModelHour {
    let cost_ok = row.cost_usd.is_finite() && row.cost_usd >= 0.0;
    let priced = if cost_ok {
        row.priced_requests.min(row.requests)
    } else {
        0
    };
    ModelHour {
        model: clean_name(Some(&row.model)),
        seller: row.seller.map(|s| clean_name(Some(&s))),
        priced_requests: priced,
        cost_usd: if priced > 0 { row.cost_usd } else { 0.0 },
        ..row
    }
}

/// Drops the oldest hours above the limit. True if an hour went.
fn trim(hours: &mut Hours) -> bool {
    let mut dropped = false;
    while hours.len() > MAX_HOURS {
        dropped |= hours.pop_first().is_some();
    }
    dropped
}

/// Merges the hours of a scan into the saved hours of one agent. The scan replaces a whole saved
/// hour if it has at least the same requests and the same tokens. So a new model name or seller
/// does not count a request two times, and a new price applies.
fn merge(saved: &mut Hours, scan: &Hours) -> Merge {
    let mut kept: BTreeSet<u64> = saved.keys().copied().collect();
    let mut changed = false;
    for (start, rows) in scan {
        let old = saved.get(start);
        if old.is_some_and(|old| requests(rows) < requests(old) || tokens(rows) < tokens(old)) {
            continue;
        }
        kept.remove(start);
        if !old.is_some_and(|old| same(old, rows)) {
            saved.insert(*start, rows.clone());
            changed = true;
        }
    }
    changed |= trim(saved);
    kept.retain(|start| saved.contains_key(start));
    Merge { changed, kept }
}

/// True if the rows differ at most in the last bits of a cost.
fn same(a: &[ModelHour], b: &[ModelHour]) -> bool {
    let same_row = |(a, b): (&ModelHour, &ModelHour)| {
        let limit = SAME_COST * a.cost_usd.abs().max(b.cost_usd.abs());
        (a.cost_usd - b.cost_usd).abs() <= limit
            && (&a.model, &a.seller, a.tokens) == (&b.model, &b.seller, b.tokens)
            && (a.requests, a.priced_requests) == (b.requests, b.priced_requests)
    };
    a.len() == b.len() && a.iter().zip(b).all(same_row)
}

/// The hours of a report: the scan, with each kept saved hour that starts in the period. Also
/// the number of requests in these saved hours.
fn report_rows(
    scan: &Hours,
    saved: &Hours,
    kept: &BTreeSet<u64>,
    since_ms: u64,
) -> (Vec<HourRow>, u64) {
    let mut rows: BTreeMap<u64, &Vec<ModelHour>> = scan.iter().map(|(s, r)| (*s, r)).collect();
    let mut saved_only = 0u64;
    for start in kept {
        // The hour that holds the start of the period comes from the scan only.
        if start.saturating_mul(1000) < since_ms {
            continue;
        }
        if let Some(old) = saved.get(start) {
            saved_only = saved_only.saturating_add(requests(old));
            rows.insert(*start, old);
        }
    }
    let rows = rows.into_iter().map(|(start, r)| hour_row(start, r));
    (rows.collect(), saved_only)
}
