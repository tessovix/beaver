//! The file system shell of the meter: finds the session logs and reads them.

use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use super::collect::{Collector, ENTRY_CAP, Filter, Records};

/// Session log directories. `$CLAUDE_CONFIG_DIR` (a comma list) gives `<entry>/projects`.
///
/// Without it, the result has each of these that exists: `claude/projects` in `$XDG_CONFIG_HOME`
/// (else in `.config` in the home directory), and `.claude/projects` in the home directory
/// (`USERPROFILE` on Windows).
pub fn default_dirs() -> Vec<PathBuf> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    default_dirs_with(cfg!(windows), &env, &|path| path.is_dir())
}

fn default_dirs_with(
    windows: bool,
    env: &dyn Fn(&str) -> Option<String>,
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let projects = |config: PathBuf| config.join("projects");
    if let Some(list) = env("CLAUDE_CONFIG_DIR") {
        return list
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| projects(PathBuf::from(entry)))
            .collect();
    }
    let home = env(if windows { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let xdg = env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    let configs = [
        xdg.map(|c| c.join("claude")),
        home.map(|h| h.join(".claude")),
    ];
    configs
        .into_iter()
        .flatten()
        .map(projects)
        .filter(|dir| exists(dir))
        .collect()
}

/// Reads each `.jsonl` file in the `roots` and below them, each file one time. Does not follow
/// symbolic links below a root.
///
/// Fails only if no root can be read. Other failures are counted in the records.
pub fn scan(roots: &[PathBuf], filter: Filter) -> io::Result<Records> {
    let mut collector = Collector::new(filter, ENTRY_CAP);
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    let mut errors = Vec::new();
    for root in roots {
        // A canonical root gives one path for each file, also if two roots overlap.
        match fs::canonicalize(root).and_then(fs::read_dir) {
            Ok(entries) => list(entries, &mut dirs, &mut files),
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
            Ok(entries) => list(entries, &mut dirs, &mut files),
            Err(_) => collector.unreadable_file(),
        }
    }
    // A fixed order makes the result of a tie the same on each run.
    files.sort_unstable();
    files.dedup();
    for path in files {
        match File::open(path) {
            Ok(file) => collector.add_file(BufReader::new(file)),
            Err(_) => collector.unreadable_file(),
        }
    }
    Ok(collector.finish())
}

/// Adds the directories and session logs of one directory. A link is neither of the two.
fn list(entries: fs::ReadDir, dirs: &mut Vec<PathBuf>, files: &mut Vec<PathBuf>) {
    for entry in entries.filter_map(Result::ok) {
        // `file_type` does not follow a symbolic link.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            dirs.push(entry.path());
        } else if kind.is_file() && entry.file_name().as_encoded_bytes().ends_with(b".jsonl") {
            files.push(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(vars: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    fn projects(configs: &[&str]) -> Vec<PathBuf> {
        configs
            .iter()
            .map(|c| PathBuf::from(c).join("projects"))
            .collect()
    }

    #[test]
    fn default_dirs_follow_the_list_or_the_locations_that_exist() {
        let all = |_: &Path| true;
        let list = env(&[("CLAUDE_CONFIG_DIR", "/a, /b,,"), ("HOME", "/h")]);
        assert_eq!(
            default_dirs_with(false, &list, &|_| false),
            projects(&["/a", "/b"])
        );
        let xdg = env(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]);
        assert_eq!(
            default_dirs_with(false, &xdg, &all),
            projects(&["/x/claude", "/h/.claude"])
        );
        let only_home = |p: &Path| p.starts_with("/h/.claude");
        assert_eq!(
            default_dirs_with(false, &xdg, &only_home),
            projects(&["/h/.claude"])
        );
        let homes = env(&[("HOME", "/h"), ("USERPROFILE", "/u")]);
        assert_eq!(
            default_dirs_with(false, &homes, &all),
            projects(&["/h/.config/claude", "/h/.claude"])
        );
        assert_eq!(
            default_dirs_with(true, &homes, &all),
            projects(&["/u/.config/claude", "/u/.claude"])
        );
        assert!(default_dirs_with(false, &env(&[]), &all).is_empty());
    }
}
