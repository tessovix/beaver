//! Reads the files of a task from the disk, with the rules of [`super::rules`]. One bad file
//! refuses all files. Each function does blocking I/O.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use super::rules::{FileRule, MAX_FILE_BYTES, MAX_TOTAL_BYTES, path_rule, root_rule};
use super::{DelegateError, secrets};

#[cfg(test)]
mod tests;

const MAX_SHOWN_CHARS: usize = 200;

/// One file that can go to the provider.
pub(super) struct Loaded {
    /// The real path from the project root, with `/`.
    pub(super) name: String,
    pub(super) text: String,
}

/// The canonical project root: `given`, else the current directory.
pub(super) fn project_root(
    given: Option<&Path>,
    current: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, DelegateError> {
    let root = given.or(current).and_then(|path| path.canonicalize().ok());
    // With no home directory, Beaver cannot do the check, so it refuses.
    let home = home.and_then(|path| path.canonicalize().ok());
    match (root, home) {
        (Some(root), Some(home)) if root.is_dir() && root_rule(&root, &home) => Ok(root),
        _ => Err(DelegateError::Root),
    }
}

/// The path of the caller as one short line.
fn shown(path: &str) -> String {
    let visible = path.chars().filter(|c| !c.is_control());
    visible.take(MAX_SHOWN_CHARS).collect()
}

/// Reads one file of the project `root`. `root` is canonical.
fn read(root: &Path, given: &str) -> Result<Loaded, FileRule> {
    path_rule(Path::new(given))?;
    let real = root.join(given).canonicalize();
    let real = real.map_err(|_| FileRule::Missing)?;
    let relative = real.strip_prefix(root).map_err(|_| FileRule::Outside)?;
    // The real path can have a different name, such as the target of a link.
    path_rule(&real)?;
    // The open of a pipe waits, so the type is checked first.
    if !real.metadata().map_err(|_| FileRule::Missing)?.is_file() {
        return Err(FileRule::NotFile);
    }
    let file = File::open(&real).map_err(|_| FileRule::Missing)?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| FileRule::Missing)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(FileRule::Large);
    }
    let text = String::from_utf8(bytes).map_err(|_| FileRule::Binary)?;
    if text.contains('\0') {
        return Err(FileRule::Binary);
    }
    let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
    Ok(Loaded {
        name: parts.join("/"),
        text,
    })
}

/// Reads all files of a task. `saved` are the saved provider keys.
pub(super) fn load(
    root: &Path,
    paths: &[String],
    saved: &[String],
) -> Result<Vec<Loaded>, DelegateError> {
    let mut total = 0;
    let mut files = Vec::new();
    for path in paths {
        let refuse = |rule| DelegateError::File {
            path: shown(path),
            rule,
        };
        let file = read(root, path).map_err(refuse)?;
        total += file.text.len();
        if total > MAX_TOTAL_BYTES {
            return Err(refuse(FileRule::Total));
        }
        if let Some(kind) = secrets::find(&file.text, saved) {
            return Err(refuse(FileRule::Secret(kind)));
        }
        files.push(file);
    }
    Ok(files)
}
