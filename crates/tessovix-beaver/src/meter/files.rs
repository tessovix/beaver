//! The file system shell of the meter: finds the session logs and reads them.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use super::collect::{Collector, ENTRY_CAP, Filter, Records};
use super::format::LogFormat;
use super::frames::Frames;
use super::opencode;

/// Reads each session log in the `roots` and below them, each file one time. Does not follow
/// symbolic links below a root. For OpenCode, each root is a database file.
///
/// Fails only if no root can be read. Other failures are counted in the records.
pub fn scan(roots: &[PathBuf], filter: Filter, format: LogFormat) -> io::Result<Records> {
    scan_with(roots, filter, format, false)
}

/// Like [`scan`]. With `trace`, the records also hold the events of the cost breakdown.
pub(super) fn scan_with(
    roots: &[PathBuf],
    filter: Filter,
    format: LogFormat,
    trace: bool,
) -> io::Result<Records> {
    let mut collector = Collector::new(filter, ENTRY_CAP).format(format);
    if trace {
        collector = collector.traced();
    }
    if format == LogFormat::OpenCode {
        return opencode::scan(roots, collector);
    }
    let mut files = Vec::new();
    let mut compressed = Vec::new();
    let mut dirs = Vec::new();
    let mut errors = Vec::new();
    for root in roots {
        // A canonical root gives one path for each file, also if two roots overlap.
        match fs::canonicalize(root).and_then(fs::read_dir) {
            Ok(entries) => list(format, entries, &mut dirs, &mut files, &mut compressed),
            Err(e) => errors.push(e),
        }
    }
    if errors.len() == roots.len()
        && let Some(first) = errors.drain(..).next()
    {
        return Err(first);
    }
    errors.iter().for_each(|_| collector.unreadable_file());
    while let Some(next) = dirs.pop() {
        match fs::read_dir(next) {
            Ok(entries) => list(format, entries, &mut dirs, &mut files, &mut compressed),
            Err(_) => collector.unreadable_file(),
        }
    }
    // A fixed order makes the result of a tie the same on each run.
    files.sort_unstable();
    files.dedup();
    if format.compresses_logs() {
        compressed.sort_unstable();
        compressed.dedup();
        collector.compressed_files(compressed.len());
    }
    for path in format.select(files) {
        match open(format, &path) {
            Ok(reader) => collector.add_file(reader),
            Err(_) => collector.unreadable_file(),
        }
    }
    Ok(collector.finish())
}

/// The lines of one log file, decompressed if necessary.
fn open(format: LogFormat, path: &Path) -> io::Result<Box<dyn BufRead>> {
    let file = BufReader::new(File::open(path)?);
    Ok(if format.is_compressed(path) {
        Box::new(BufReader::new(Frames::new(file)))
    } else {
        Box::new(file)
    })
}

/// Adds the directories, session logs and compressed logs of one directory. A link is none of
/// these.
fn list(
    format: LogFormat,
    entries: fs::ReadDir,
    dirs: &mut Vec<PathBuf>,
    files: &mut Vec<PathBuf>,
    compressed: &mut Vec<PathBuf>,
) {
    for entry in entries.filter_map(Result::ok) {
        // `file_type` does not follow a symbolic link.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            dirs.push(entry.path());
        } else if kind.is_file() {
            let name = entry.file_name();
            let name = name.as_encoded_bytes();
            if format.is_log(name) {
                files.push(entry.path());
            } else if name.ends_with(b".jsonl.zst") {
                compressed.push(entry.path());
            }
        }
    }
}
