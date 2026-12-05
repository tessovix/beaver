//! The places where the automatic update does not run.

use std::fmt;
use std::path::Path;

const STATUS_FILE: &str = "/proc/self/status";
#[cfg(unix)]
const OTHERS_WRITE: u32 = 0o002;
#[cfg(unix)]
const STICKY: u32 = 0o1000;

/// Why Beaver does not update itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// `BEAVER_NO_UPDATE` has a value.
    EnvVariable,
    /// The setting `update.auto` is false.
    Setting,
    /// Beaver runs in a container.
    Container,
    /// The user cannot write the directory of the program.
    NotWritable,
    /// Each user can write the directory of the program, and it has no sticky bit.
    SharedDirectory,
    /// Beaver runs as root, or Beaver cannot find the user.
    Root,
    /// The program is in the `target` directory of a Cargo project: a developer build.
    DeveloperBuild,
}

impl SkipReason {
    /// True if a user command cannot update either. The other reasons stop only the automatic
    /// update.
    pub fn blocks_command(&self) -> bool {
        !matches!(self, Self::EnvVariable | Self::Setting)
    }
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EnvVariable => "BEAVER_NO_UPDATE is set",
            Self::Setting => "the setting update.auto is false",
            Self::Container => "Beaver runs in a container: pull a new image",
            Self::NotWritable => "you cannot write the directory of the program",
            Self::SharedDirectory => "each user can write the directory of the program",
            Self::Root => "Beaver runs as root, or cannot find its user",
            Self::DeveloperBuild => {
                "the program is in a Cargo target directory (a developer build)"
            }
        })
    }
}

/// The facts that decide the skip. [`Facts::probe`] reads them from the system.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// The value of `BEAVER_NO_UPDATE`.
    pub no_update: Option<&'a str>,
    /// The setting `update.auto`.
    pub auto_setting: bool,
    /// Beaver runs in a container.
    pub container: bool,
    /// The user can make a file in the directory of the program.
    pub writable: bool,
    /// Each user can write the directory of the program, and it has no sticky bit.
    pub shared_directory: bool,
    /// Beaver runs as root, or cannot find its user.
    pub root: bool,
    /// The program is in the `target` directory of a Cargo project.
    pub developer_build: bool,
}

impl<'a> Facts<'a> {
    /// Reads the facts about `exe` from the system.
    pub fn probe(
        no_update: Option<&'a str>,
        auto_setting: bool,
        container: bool,
        exe: &Path,
    ) -> Self {
        Self {
            no_update,
            auto_setting,
            container,
            writable: program_dir_is_writable(exe),
            shared_directory: exe.parent().is_some_and(is_shared_directory),
            root: is_root(),
            developer_build: is_developer_build(exe),
        }
    }
}

/// The first reason that stops the update, or `None`.
pub fn skip_reason(facts: &Facts) -> Option<SkipReason> {
    if facts.no_update.is_some_and(|value| !value.is_empty()) {
        return Some(SkipReason::EnvVariable);
    }
    let reasons = [
        (!facts.auto_setting, SkipReason::Setting),
        (facts.container, SkipReason::Container),
        (facts.root, SkipReason::Root),
        (facts.developer_build, SkipReason::DeveloperBuild),
        (facts.shared_directory, SkipReason::SharedDirectory),
        (!facts.writable, SkipReason::NotWritable),
    ];
    reasons
        .into_iter()
        .find_map(|(applies, reason)| applies.then_some(reason))
}

/// True if each user can write a directory with this mode, and the mode has no sticky bit.
#[cfg(unix)]
pub(super) fn mode_is_shared(mode: u32) -> bool {
    mode & OTHERS_WRITE != 0 && mode & STICKY == 0
}

#[cfg(unix)]
fn is_shared_directory(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    // Beaver cannot read the mode: fail closed.
    std::fs::metadata(dir).map_or(true, |meta| mode_is_shared(meta.mode()))
}

#[cfg(not(unix))]
fn is_shared_directory(_dir: &Path) -> bool {
    false
}

/// The effective user id in the text of `/proc/self/status`: the second number of the `Uid` line.
pub(super) fn effective_uid(status: &str) -> Option<u32> {
    let line = status.lines().find_map(|line| line.strip_prefix("Uid:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// True if the effective user is root. If Beaver cannot find the user, it is true: fail closed.
fn is_root() -> bool {
    std::fs::read_to_string(STATUS_FILE)
        .ok()
        .and_then(|text| effective_uid(&text))
        .is_none_or(|uid| uid == 0)
}

/// True if a directory of `exe` is named `target`, has a `debug` or `release` directory, and has
/// a `Cargo.toml` in its parent.
fn is_developer_build(exe: &Path) -> bool {
    exe.ancestors().any(|dir| {
        dir.file_name().is_some_and(|name| name == "target")
            && (dir.join("debug").is_dir() || dir.join("release").is_dir())
            && dir
                .parent()
                .is_some_and(|parent| parent.join("Cargo.toml").is_file())
    })
}

/// True if the user can make a file in the directory of `exe`. The new program goes there.
fn program_dir_is_writable(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else {
        return false;
    };
    let probe = dir.join(format!(".beaver-probe-{}", uuid::Uuid::new_v4().simple()));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    std::fs::remove_file(&probe).ok();
    made
}

/// Checks `is_developer_build` for tests.
#[cfg(test)]
pub(super) fn developer_build(exe: &Path) -> bool {
    is_developer_build(exe)
}
