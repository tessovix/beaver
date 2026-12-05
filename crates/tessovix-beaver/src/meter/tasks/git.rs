//! The commits of the repositories of the transcripts, from `git log`. Each call has a timeout and
//! an output limit. A failure gives no data for that directory, never an error for the run.

use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::super::trace::{Origin, salted_hash};
use super::{Commit, GitData};

/// Most working directories that the meter asks git about.
pub(super) const MAX_CWDS: usize = 64;
/// Most commits of one repository.
pub(super) const MAX_COMMITS: usize = 5_000;
/// Most changed files of one repository, in all its commits.
pub(super) const MAX_FILES: usize = 100_000;
const TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(10);
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
/// The start of a commit line of the log format. A path line cannot start with it.
const RECORD: char = '\u{1e}';
/// The separator of the time and the subject in a commit line.
const UNIT: char = '\u{1f}';
const REVERT_PREFIX: &str = "Revert \"";
/// The subject starts of a Conventional Commits fix.
const FIX_PREFIXES: [&str; 2] = ["fix:", "fix("];
/// Lock and generated files. Many commits change them, so they are no sign of rework. The parser
/// drops them, thus the fix-up test and the re-edit test ignore them.
const IGNORED_FILES: [&str; 7] = [
    "Cargo.lock",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "poetry.lock",
    "uv.lock",
    "go.sum",
];
/// Commit time is in seconds. The last millisecond of that second puts the commit after the
/// requests of the same second.
const LAST_MS_OF_SECOND: u64 = 999;

/// The working directories of the transcripts, the most used first.
pub(in crate::meter) fn cwds(origins: &[Origin]) -> Vec<&str> {
    let mut counts: HashMap<&str, u64> = HashMap::new();
    for cwd in origins.iter().filter_map(|o| o.cwd.as_deref()) {
        *counts.entry(cwd).or_default() += 1;
    }
    let mut list: Vec<(&str, u64)> = counts.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    list.into_iter().map(|(cwd, _)| cwd).collect()
}

/// The commits of the repositories of `cwds` since `since_ms` minus 24 hours. `run` runs git with
/// the arguments and gives its output, or `None`. `exists` is true if a directory exists.
pub(in crate::meter) fn load(
    cwds: &[&str],
    since_ms: u64,
    run: impl Fn(&[&str]) -> Option<String>,
    exists: impl Fn(&str) -> bool,
) -> GitData {
    let mut data = GitData {
        since_ms,
        without_data: cwds.len().saturating_sub(MAX_CWDS) as u64,
        ..GitData::default()
    };
    let mut roots: Vec<String> = Vec::new();
    let mut root_of: Vec<(&str, usize)> = Vec::new();
    for cwd in cwds.iter().take(MAX_CWDS) {
        let Some(root) = Some(*cwd)
            .filter(|c| exists(c))
            .and_then(|c| top_level(&run, c))
        else {
            data.without_data += 1;
            continue;
        };
        let index = roots.iter().position(|r| *r == root).unwrap_or_else(|| {
            roots.push(root);
            roots.len() - 1
        });
        root_of.push((cwd, index));
    }
    let since_secs = since_ms.saturating_sub(super::REWORK_WINDOW_MS) / 1_000;
    let mut kept: Vec<Option<usize>> = Vec::with_capacity(roots.len());
    for root in &roots {
        let commits = log(&run, root, since_secs);
        kept.push(commits.is_some().then_some(data.commits.len()));
        if let Some(commits) = commits {
            data.commits.push(commits);
            data.roots.push(root.clone());
        }
    }
    for (cwd, index) in root_of {
        match kept.get(index).copied().flatten() {
            Some(kept) => {
                data.root_of.insert(cwd.to_owned(), kept);
            }
            None => data.without_data += 1,
        }
    }
    data
}

/// The repository root of `cwd`.
fn top_level(run: &impl Fn(&[&str]) -> Option<String>, cwd: &str) -> Option<String> {
    let args = [
        "-C",
        cwd,
        "-c",
        "core.fsmonitor=false",
        "rev-parse",
        "--show-toplevel",
    ];
    let output = run(&args)?;
    let root = output.trim_end_matches(['\n', '\r']);
    (!root.is_empty() && !root.contains('\n')).then(|| root.to_owned())
}

/// The commits of `root` since `since_secs`, oldest first.
fn log(
    run: &impl Fn(&[&str]) -> Option<String>,
    root: &str,
    since_secs: u64,
) -> Option<Vec<Commit>> {
    let since = format!("--since=@{since_secs}");
    let max = format!("--max-count={MAX_COMMITS}");
    let format = format!("--format={RECORD}%ct{UNIT}%s");
    let args = [
        "-C",
        root,
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.quotePath=false",
        "-c",
        "log.showSignature=false",
        "--no-pager",
        "log",
        "--no-merges",
        "--no-color",
        "--no-ext-diff",
        &since,
        &max,
        &format,
        "--name-only",
    ];
    Some(parse_log(&run(&args)?, root))
}

/// The commits of a `git log` output, oldest first. Paths are salted hashes of `root/path`. The
/// parser reads only the start of a subject, and drops it at once. It skips garbage lines.
pub(super) fn parse_log(output: &str, root: &str) -> Vec<Commit> {
    let mut commits: Vec<Commit> = Vec::new();
    let mut files = 0usize;
    let mut in_commit = false;
    for line in output.lines() {
        if let Some(header) = line.strip_prefix(RECORD) {
            in_commit = commits.len() < MAX_COMMITS && header_of(header, &mut commits);
            continue;
        }
        // Git quotes a path with special characters. Such a path cannot match an edit.
        let path_line = !line.is_empty() && !line.starts_with('"') && !is_ignored(line);
        let Some(commit) = commits.last_mut().filter(|_| in_commit && path_line) else {
            continue;
        };
        if files < MAX_FILES {
            files += 1;
            commit
                .files
                .push(salted_hash(&format!("{root}/{line}").as_str()));
        }
    }
    commits.reverse();
    commits
}

/// True if the base name of `path` is a lock or generated file.
fn is_ignored(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    IGNORED_FILES.contains(&name)
}

/// Adds the commit of a header line. False if the line is not valid.
fn header_of(header: &str, commits: &mut Vec<Commit>) -> bool {
    let Some((secs, subject)) = header.split_once(UNIT) else {
        return false;
    };
    let Ok(secs) = secs.parse::<u64>() else {
        return false;
    };
    commits.push(Commit {
        ts_ms: secs.saturating_mul(1_000).saturating_add(LAST_MS_OF_SECOND),
        files: Vec::new(),
        is_revert: subject.starts_with(REVERT_PREFIX),
        is_fix: FIX_PREFIXES
            .iter()
            .any(|prefix| subject.starts_with(prefix)),
    });
    true
}

/// Runs git with `args`: no shell, no input, a timeout, and an output limit. `None` on a failure.
pub(in crate::meter) fn run_git(args: &[&str]) -> Option<String> {
    let mut child = Command::new("git")
        .args(args)
        // An inherited repository setting would replace the directory of `-C`.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    // One byte more than the limit shows that the output is too long.
    let limit = MAX_OUTPUT_BYTES as u64 + 1;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(limit)
            .read_to_end(&mut bytes)
            .ok()
            .map(|_| bytes)
    });
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            _ => break None,
        }
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let bytes = reader.join().ok()??;
    let valid = status.is_some_and(|s| s.success()) && bytes.len() <= MAX_OUTPUT_BYTES;
    valid.then(|| String::from_utf8_lossy(&bytes).into_owned())
}
