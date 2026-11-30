//! The file system shell of the saved hours.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;

use super::{Agents, Merge, READ_NOTE, WRITE_NOTE, merge, parse, to_bytes};
use crate::meter::hours::Hours;
use crate::settings::replace_file;

/// Longest file that Beaver reads or writes.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The result of one save.
pub(super) struct Update {
    /// The merged hours of the agent. `None`: Beaver cannot use the file.
    pub(super) saved: Option<(Hours, Merge)>,
    pub(super) note: Option<&'static str>,
}

/// Merges the hours of a scan of `agent` into the file at `path`. Writes only if the data
/// changes. Does not change a file that it cannot use.
pub(super) fn update(path: &Path, agent: &str, scan: &Hours) -> Update {
    let Some(mut agents) = read(path) else {
        return Update {
            saved: None,
            note: Some(READ_NOTE),
        };
    };
    let mut hours = agents.remove(agent).unwrap_or_default();
    let merge = merge(&mut hours, scan);
    let mut note = None;
    if merge.changed {
        agents.insert(agent.to_owned(), hours);
        note = write(path, &agents).err().map(|_| WRITE_NOTE);
        hours = agents.remove(agent).unwrap_or_default();
    }
    Update {
        saved: Some((hours, merge)),
        note,
    }
}

/// The data of the file. A missing file has no data. `None`: Beaver cannot use the file.
fn read(path: &Path) -> Option<Agents> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(Agents::new()),
        Err(_) => return None,
    };
    let mut bytes = Vec::new();
    // One byte more than the limit shows that the file is too long.
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    parse(&bytes)
}

/// Replaces the file through a temporary file that only the user can read (Unix).
fn write(path: &Path, agents: &Agents) -> io::Result<()> {
    let bytes = to_bytes(agents)?;
    // Beaver must be able to read the file again.
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    replace_file(path, &bytes)
}
