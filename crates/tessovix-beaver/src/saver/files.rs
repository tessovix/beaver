//! The two files of the effort saver in the data directory: the numbers of the last breakdown,
//! and the shadow events. Each write goes through a temporary file and a rename.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use super::effort::{EffortStats, ShadowEvent};
use crate::settings::replace_file;

const STATS_FILE: &str = "effort-stats.json";
const SHADOW_FILE: &str = "effort-shadow.jsonl";
/// The most repositories in the numbers file.
pub const MAX_REPOS: usize = 64;
/// The most lines in the shadow file. The oldest lines go first.
pub const MAX_SHADOW_LINES: usize = 10_000;
/// The most bytes in the shadow file. The oldest lines go first.
pub const MAX_SHADOW_BYTES: usize = 2 * 1024 * 1024;
/// A numbers file that is larger than this is not a file of Beaver.
const MAX_STATS_BYTES: u64 = 1024 * 1024;

/// The numbers file in the data directory `dir`.
pub fn stats_path(dir: &Path) -> PathBuf {
    dir.join(STATS_FILE)
}

/// The shadow file in the data directory `dir`.
pub fn shadow_path(dir: &Path) -> PathBuf {
    dir.join(SHADOW_FILE)
}

fn read_limited(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(limit)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// Saves the numbers. It keeps the first 64 repositories.
pub fn save_stats(path: &Path, stats: &EffortStats) -> std::io::Result<()> {
    let mut stats = stats.clone();
    stats.repos.truncate(MAX_REPOS);
    let text = serde_json::to_vec(&stats).map_err(std::io::Error::other)?;
    replace_file(path, &text)
}

/// The numbers file. A file that is missing, too large, or not valid gives `None`.
pub fn load_stats(path: &Path) -> Option<EffortStats> {
    let bytes = read_limited(path, MAX_STATS_BYTES + 1)?;
    if bytes.len() as u64 > MAX_STATS_BYTES {
        return None;
    }
    let mut stats: EffortStats = serde_json::from_slice(&bytes).ok()?;
    stats.repos.truncate(MAX_REPOS);
    Some(stats)
}

/// The events of the shadow file, the oldest first. A line that is not valid does not count.
pub fn read_shadow(path: &Path) -> Vec<ShadowEvent> {
    let Some(bytes) = read_limited(path, MAX_SHADOW_BYTES as u64) else {
        return Vec::new();
    };
    bytes
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// Adds one event. The file keeps the newest lines: at most 10,000 lines and 2 MiB.
pub fn append_shadow(path: &Path, event: &ShadowEvent) -> std::io::Result<()> {
    let mut lines: Vec<String> = read_limited(path, MAX_SHADOW_BYTES as u64)
        .map(|bytes| {
            String::from_utf8_lossy(&bytes)
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    lines.push(serde_json::to_string(event).map_err(std::io::Error::other)?);
    let mut keep = 0;
    let mut bytes = 0;
    for line in lines.iter().rev().take(MAX_SHADOW_LINES) {
        let size = line.len() + 1;
        if bytes + size > MAX_SHADOW_BYTES {
            break;
        }
        bytes += size;
        keep += 1;
    }
    let mut text = lines[lines.len() - keep..].join("\n");
    text.push('\n');
    replace_file(path, text.as_bytes())
}
