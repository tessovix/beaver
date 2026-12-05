//! The compare and the install. The code reads and writes through `std::io`: call it from a
//! blocking thread.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::UpdateError;
use super::digest::{
    Asset, Hasher, MAX_DIGEST_BYTES, MAX_VERSION_BYTES, Version, hash_reader, parse_digest,
    parse_version,
};

/// The largest program that Beaver installs: 64 MiB.
pub const MAX_BINARY_BYTES: u64 = 64 * 1024 * 1024;
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const CHUNK_BYTES: usize = 64 * 1024;
#[cfg(unix)]
const PROGRAM_MODE: u32 = 0o755;
const STALE_TEMP_AGE: Duration = Duration::from_secs(60 * 60);
const TEMP_PREFIX: &str = ".beaver-update-";
const TEMP_SUFFIX: &str = ".tmp";

/// The source of the release files. A test gives a fake source.
pub trait Fetch {
    /// Opens the stream of the release file `name`.
    fn open(&self, name: &str) -> Result<Box<dyn Read + Send>, UpdateError>;
}

/// The result of an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The running program is the newest release.
    UpToDate,
    /// A newer release exists.
    Available,
    /// Beaver installed the newest release.
    Updated,
    /// Beaver installed the newest release, but it could not keep the old program.
    UpdatedWithoutBackup,
}

impl Outcome {
    /// The message for the user.
    pub fn message(self) -> &'static str {
        match self {
            Self::UpToDate => "Beaver is up to date.",
            Self::Available => "A newer Beaver is available.",
            Self::Updated => "Beaver updated. Run it again to use the new version.",
            Self::UpdatedWithoutBackup => {
                "Beaver updated, but it could not keep the old program as a .old file. Run it \
                 again to use the new version."
            }
        }
    }

    /// True if Beaver installed a new program.
    pub fn is_updated(self) -> bool {
        matches!(self, Self::Updated | Self::UpdatedWithoutBackup)
    }
}

fn read_small(fetch: &dyn Fetch, name: &str, limit: u64) -> Result<String, UpdateError> {
    let mut text = String::new();
    fetch
        .open(name)?
        .take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|source| UpdateError::Download {
            name: name.to_owned(),
            source,
        })?;
    Ok(text)
}

/// The digest of the newest release if its version is higher than `local` and its digest differs
/// from the digest of `exe`. Else `None`. The version stops a rollback to an old release. The
/// digest is the check of the file.
pub fn newest(
    exe: &Path,
    fetch: &dyn Fetch,
    asset: Asset,
    local: Version,
) -> Result<Option<String>, UpdateError> {
    let remote_version = parse_version(&read_small(fetch, asset.version, MAX_VERSION_BYTES)?)?;
    if remote_version <= local {
        return Ok(None);
    }
    let text = read_small(fetch, asset.digest, MAX_DIGEST_BYTES)?;
    let remote = parse_digest(&text, asset.binary)?;
    let own = File::open(exe)
        .and_then(hash_reader)
        .map_err(UpdateError::ReadSelf)?;
    Ok((own != remote).then_some(remote))
}

/// Installs the newest release over `exe` if it is newer. The limit is [`MAX_BINARY_BYTES`].
pub fn update(
    exe: &Path,
    fetch: &dyn Fetch,
    asset: Asset,
    local: Version,
    deadline: Instant,
) -> Result<Outcome, UpdateError> {
    let Some(digest) = newest(exe, fetch, asset, local)? else {
        return Ok(Outcome::UpToDate);
    };
    let kept = install(exe, fetch, asset, &digest, MAX_BINARY_BYTES, deadline)?;
    Ok(match kept {
        true => Outcome::Updated,
        false => Outcome::UpdatedWithoutBackup,
    })
}

/// A temporary file. It is removed on each exit, also after the rename (then it is gone).
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_file(&self.0).ok();
    }
}

fn create_temp(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(PROGRAM_MODE);
    }
    options.open(path)
}

/// Removes the temporary files of an update that stopped, if they are older than one hour. It
/// ignores errors, and it removes only regular files: never a link.
pub(super) fn remove_stale_temps(dir: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(TEMP_PREFIX) && name.ends_with(TEMP_SUFFIX)) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let age = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok());
        if meta.is_file() && age.is_some_and(|age| age > STALE_TEMP_AGE) {
            fs::remove_file(entry.path()).ok();
        }
    }
}

/// Downloads the program to a file next to `exe`, and checks the size, the ELF magic, and
/// `digest`. The whole install must end before `deadline`. Then it copies the mode of `exe`,
/// keeps `exe` as `<exe>.old`, and renames the new file over `exe`. On a failure, `exe` stays as
/// it is, and the temporary file is gone. The new file never runs. Returns false if the download
/// is good but Beaver could not keep the old program.
pub fn install(
    exe: &Path,
    fetch: &dyn Fetch,
    asset: Asset,
    digest: &str,
    limit: u64,
    deadline: Instant,
) -> Result<bool, UpdateError> {
    let dir = exe.parent().ok_or_else(|| {
        UpdateError::Write(io::Error::new(io::ErrorKind::NotFound, "no directory"))
    })?;
    remove_stale_temps(dir, SystemTime::now());
    let reader = fetch.open(asset.binary)?;
    let unique = uuid::Uuid::new_v4().simple();
    let temp = Temp(dir.join(format!("{TEMP_PREFIX}{unique}{TEMP_SUFFIX}")));
    let file = create_temp(&temp.0).map_err(UpdateError::Write)?;
    copy_checked(reader, file, asset.binary, limit, digest, deadline)?;
    let mode = fs::metadata(exe)
        .map_err(UpdateError::ReadSelf)?
        .permissions();
    fs::set_permissions(&temp.0, mode).map_err(UpdateError::Replace)?;
    let kept = keep_old(exe, dir, &unique.to_string());
    // The rename is atomic: the executable is never missing.
    fs::rename(&temp.0, exe).map_err(UpdateError::Replace)?;
    Ok(kept)
}

/// Makes `<exe>.old`: a hard link, else a copy. It never removes the old backup before the new
/// one is ready. Returns false if it makes no backup.
fn keep_old(exe: &Path, dir: &Path, unique: &str) -> bool {
    let mut old = exe.as_os_str().to_owned();
    old.push(".old");
    let staged = Temp(dir.join(format!("{TEMP_PREFIX}old-{unique}{TEMP_SUFFIX}")));
    let made = fs::hard_link(exe, &staged.0).or_else(|_| fs::copy(exe, &staged.0).map(drop));
    made.is_ok() && fs::rename(&staged.0, PathBuf::from(old)).is_ok()
}

fn copy_checked(
    reader: Box<dyn Read + Send>,
    mut file: File,
    name: &str,
    limit: u64,
    digest: &str,
    deadline: Instant,
) -> Result<(), UpdateError> {
    // One byte more than the limit shows that the body is too large.
    let mut reader = reader.take(limit.saturating_add(1));
    let mut hasher = Hasher::default();
    let mut chunk = vec![0_u8; CHUNK_BYTES];
    let mut head: Vec<u8> = Vec::with_capacity(ELF_MAGIC.len());
    let mut total = 0_u64;
    let download = |source: io::Error| UpdateError::Download {
        name: name.to_owned(),
        source,
    };
    loop {
        if Instant::now() >= deadline {
            return Err(download(io::ErrorKind::TimedOut.into()));
        }
        let count = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(source) => return Err(download(source)),
        };
        total += count as u64;
        if total > limit {
            return Err(UpdateError::TooLarge);
        }
        head.extend(chunk[..count].iter().take(ELF_MAGIC.len() - head.len()));
        hasher.update(&chunk[..count]);
        file.write_all(&chunk[..count])
            .map_err(UpdateError::Write)?;
    }
    if head != ELF_MAGIC {
        return Err(UpdateError::NotElf);
    }
    if hasher.finish() != digest {
        return Err(UpdateError::Mismatch);
    }
    file.sync_all().map_err(UpdateError::Write)
}
