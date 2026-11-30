//! Container mode. In a container, Beaver listens on all addresses of the container, and the
//! container publishes the ports on the host. Beaver edits only the agent files that the user
//! mounts.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// The variable that selects container mode with the value `1`.
pub const CONTAINER_VAR: &str = "BEAVER_CONTAINER";
/// Why container mode has no autostart.
pub const NO_AUTOSTART: &str = "Autostart is not available in a container. The restart policy \
     of the container starts Beaver again.";
/// Files that a container runtime makes in each container.
const MARKERS: [&str; 2] = ["/.dockerenv", "/run/.containerenv"];
const MOUNTINFO: &str = "/proc/self/mountinfo";

/// The variable selects container mode on a machine that is not a container.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "BEAVER_CONTAINER=1 is only for a container, and /.dockerenv and /run/.containerenv do \
     not exist: remove the variable"
)]
pub struct NotAContainer;

/// Where the program runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Place {
    /// On the machine of the user.
    #[default]
    Native,
    /// In a container.
    Container {
        /// The mount points of the container.
        mounts: Vec<PathBuf>,
    },
}

impl Place {
    /// Reads where this program runs. Fails if the variable selects container mode and no
    /// marker file of a container exists.
    pub fn detect() -> Result<Self, NotAContainer> {
        let value = std::env::var(CONTAINER_VAR).ok();
        detect_with(value.as_deref(), &|path| path.exists(), &|| {
            std::fs::read_to_string(MOUNTINFO)
        })
    }

    /// True in container mode.
    pub fn is_container(&self) -> bool {
        matches!(self, Place::Container { .. })
    }

    /// The default listen address of `port`.
    pub fn listen(&self, port: u16) -> String {
        match self {
            Place::Native => crate::ports::local_listen(port),
            Place::Container { .. } => format!("0.0.0.0:{port}"),
        }
    }

    /// True if Beaver may edit the config file at `file`. In a container, the directory of the
    /// file, or a directory above it other than `/`, must be a mount point.
    pub fn manages(&self, file: &Path) -> bool {
        let Place::Container { mounts } = self else {
            return true;
        };
        file.parent().is_some_and(|dir| {
            dir.ancestors()
                // The root and the empty path have no parent.
                .filter(|dir| dir.parent().is_some())
                .any(|dir| mounts.iter().any(|mount| mount == dir))
        })
    }
}

fn detect_with(
    value: Option<&str>,
    exists: &dyn Fn(&Path) -> bool,
    mountinfo: &dyn Fn() -> io::Result<String>,
) -> Result<Place, NotAContainer> {
    if value != Some("1") {
        return Ok(Place::Native);
    }
    if !MARKERS.iter().any(|marker| exists(Path::new(marker))) {
        return Err(NotAContainer);
    }
    // With no list of mounts, Beaver manages no agent file.
    let mounts = mountinfo()
        .inspect_err(|e| tracing::warn!(error = %e, "cannot read the mounts"))
        .map(|text| mount_points(&text))
        .unwrap_or_default();
    Ok(Place::Container { mounts })
}

/// The mount points in the text of `mountinfo`: the fifth field of each line.
fn mount_points(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| line.split(' ').nth(4))
        .map(unescape)
        .collect()
}

/// The kernel writes a space, a tab, a line end and a backslash as `\` and three octal digits.
fn unescape(field: &str) -> PathBuf {
    let mut rest = field;
    let mut text = String::with_capacity(field.len());
    while let Some((before, after)) = rest.split_once('\\') {
        text.push_str(before);
        let code = after
            .get(..3)
            .filter(|digits| digits.bytes().all(|b| (b'0'..=b'7').contains(&b)))
            .and_then(|digits| u8::from_str_radix(digits, 8).ok())
            .filter(u8::is_ascii);
        match code {
            Some(code) => {
                text.push(char::from(code));
                rest = &after[3..];
            }
            None => {
                text.push('\\');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    PathBuf::from(text)
}
