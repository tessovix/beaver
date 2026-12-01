//! `catalog.json` in the data directory: the last good catalog, and the last try. Each function
//! that reads or writes does blocking I/O.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use super::{Catalog, FetchError, Reply, accept};
use crate::settings::replace_file;

#[cfg(test)]
mod tests;

/// The page asks for a new catalog after this time.
pub const DUE_MS: u64 = 24 * 3_600_000;
/// No new request goes out before this time after the last try.
pub const GAP_MS: u64 = 60_000;
const FILE_NAME: &str = "catalog.json";
const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
/// One write at a time in this process.
static WRITE: Mutex<()> = Mutex::new(());

/// Why Beaver cannot use the file. No message holds file content.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// The file exists, and Beaver cannot read it.
    #[error("cannot read the saved catalog")]
    Read(#[source] io::Error),
    /// Beaver cannot write the file.
    #[error("cannot write the saved catalog")]
    Write(#[source] io::Error),
    /// The file is larger than its limit.
    #[error("the file catalog.json is larger than 8 MiB")]
    TooLarge,
    /// The file is not the correct JSON.
    #[error("the file catalog.json is not valid")]
    Invalid,
}

/// The content of the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    /// The time of the last try (Unix milliseconds).
    pub attempted_ms: Option<u64>,
    /// The time of the last good catalog.
    pub fetched_ms: Option<u64>,
    /// Why the last try failed.
    pub error: Option<String>,
    /// The last good catalog.
    pub catalog: Option<Catalog>,
}

/// The location of the file: in the directory of `data_file`.
pub fn path(data_file: &Path) -> PathBuf {
    data_file.with_file_name(FILE_NAME)
}

impl Cache {
    /// Reads the file. A missing file gives an empty cache.
    pub fn read(path: &Path) -> Result<Self, CacheError> {
        let mut bytes = Vec::new();
        let limit = MAX_FILE_BYTES as u64 + 1;
        match File::open(path).and_then(|file| file.take(limit).read_to_end(&mut bytes)) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(CacheError::Read(e)),
        }
        if bytes.len() > MAX_FILE_BYTES {
            return Err(CacheError::TooLarge);
        }
        serde_json::from_slice(&bytes).map_err(|_| CacheError::Invalid)
    }

    /// True if there was no try in the last [`DUE_MS`] before the time `now_ms`.
    pub fn is_due(&self, now_ms: u64) -> bool {
        self.is_older(now_ms, DUE_MS)
    }

    /// True if there is no last try, or it is `age_ms` old, or it is after `now_ms`.
    fn is_older(&self, now_ms: u64, age_ms: u64) -> bool {
        let age = self.attempted_ms.and_then(|at| now_ms.checked_sub(at));
        age.is_none_or(|age| age >= age_ms)
    }

    fn write(&self, path: &Path) -> Result<(), CacheError> {
        let text = serde_json::to_vec(self).map_err(|e| CacheError::Write(e.into()))?;
        if text.len() > MAX_FILE_BYTES {
            return Err(CacheError::TooLarge);
        }
        replace_file(path, &text).map_err(CacheError::Write)
    }
}

/// Records the start of a try, if the last try is [`GAP_MS`] old. `false`: do not send a
/// request. A broken old file counts as empty.
pub fn claim(path: &Path, now_ms: u64) -> Result<bool, CacheError> {
    let _one = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut cache = Cache::read(path).unwrap_or_default();
    if !cache.is_older(now_ms, GAP_MS) {
        return Ok(false);
    }
    cache.attempted_ms = Some(now_ms);
    cache.write(path)?;
    Ok(true)
}

/// Checks the reply of one try with the key `key`, and saves the result. A failed try keeps the
/// last good catalog.
pub fn record(
    path: &Path,
    result: Result<Reply, FetchError>,
    key: &[u8],
    now_ms: u64,
) -> Result<(), CacheError> {
    let _one = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut cache = Cache::read(path).unwrap_or_default();
    let saved = cache.catalog.as_ref().map(|c| c.version.as_str());
    let checked = result.map_err(|e| e.to_string()).and_then(|reply| {
        let signature = reply.signature.as_deref();
        accept(&reply.body, signature, key, saved).map_err(|e| e.to_string())
    });
    cache.attempted_ms = Some(now_ms);
    match checked {
        Ok(catalog) => {
            cache.catalog = Some(catalog);
            cache.fetched_ms = Some(now_ms);
            cache.error = None;
        }
        Err(error) => {
            tracing::warn!(%error, "no new catalog");
            cache.error = Some(error);
        }
    }
    cache.write(path)
}
