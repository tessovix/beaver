//! `models.json` in the data directory: the last model list of each provider. Each function that
//! reads or writes does blocking I/O.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::{Model, ModelList};
use crate::settings::replace_file;

#[cfg(test)]
mod tests;

const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
const FULL: &str = "the model lists are too large to save";
/// One write at a time in this process.
static WRITE: Mutex<()> = Mutex::new(());

/// Why Beaver cannot use the file. No message holds file content.
#[derive(Debug, thiserror::Error)]
pub enum ModelsError {
    /// The file exists, and Beaver cannot read it.
    #[error("cannot read the model lists")]
    Read(#[source] io::Error),
    /// Beaver cannot write the file.
    #[error("cannot write the model lists")]
    Write(#[source] io::Error),
    /// The file is larger than its limit.
    #[error("the file models.json is larger than 16 MiB")]
    TooLarge,
    /// The file is not the correct JSON.
    #[error("the file models.json is not valid")]
    Invalid,
}

/// A value that changes when the file changes.
pub type Stamp = (SystemTime, u64);

/// The stamp of the file at `path`. `None` if there is no file.
pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let data = std::fs::metadata(path).ok()?;
    Some((data.modified().ok()?, data.len()))
}

/// The content of the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    providers: BTreeMap<String, ModelList>,
}

impl Cache {
    /// Reads the file. A missing file gives an empty cache.
    pub fn read(path: &Path) -> Result<Self, ModelsError> {
        let mut bytes = Vec::new();
        let limit = MAX_CACHE_BYTES as u64 + 1;
        match File::open(path).and_then(|file| file.take(limit).read_to_end(&mut bytes)) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(ModelsError::Read(e)),
        }
        if bytes.len() > MAX_CACHE_BYTES {
            return Err(ModelsError::TooLarge);
        }
        serde_json::from_slice(&bytes).map_err(|_| ModelsError::Invalid)
    }

    /// The list of a provider, if the address `base_url` gave it.
    pub fn list(&self, provider: &str, base_url: &str) -> Option<&ModelList> {
        let list = self.providers.get(provider);
        list.filter(|list| list.base_url == base_url)
    }

    /// Puts the result of one try in. A failed try keeps the last good list of the address.
    fn record(
        &mut self,
        provider: &str,
        base_url: &str,
        result: Result<BTreeMap<String, Model>, String>,
        now_ms: u64,
    ) {
        let old = self.providers.remove(provider);
        let mut list = old
            .filter(|list| list.base_url == base_url)
            .unwrap_or_else(|| ModelList {
                base_url: base_url.to_owned(),
                attempted_ms: now_ms,
                fetched_ms: None,
                error: None,
                models: BTreeMap::new(),
            });
        list.attempted_ms = now_ms;
        match result {
            Ok(models) => {
                list.models = models;
                list.fetched_ms = Some(now_ms);
                list.error = None;
            }
            Err(error) => list.error = Some(error),
        }
        self.providers.insert(provider.to_owned(), list);
    }

    fn text(&self) -> Result<Vec<u8>, ModelsError> {
        serde_json::to_vec(self).map_err(|e| ModelsError::Write(io::Error::other(e)))
    }
}

/// Records one result in the file at `path`, through a temporary file that only the user can
/// read. It drops each provider that is not in `known`. A broken old file counts as empty.
pub(super) fn record(
    path: &Path,
    known: &HashSet<String>,
    provider: &str,
    base_url: &str,
    result: Result<BTreeMap<String, Model>, String>,
    now_ms: u64,
) -> Result<(), ModelsError> {
    let _one = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut old = Cache::read(path).unwrap_or_default();
    old.providers.retain(|id, _| known.contains(id));
    let mut new = old.clone();
    new.record(provider, base_url, result, now_ms);
    let mut text = new.text()?;
    if text.len() > MAX_CACHE_BYTES {
        old.record(provider, base_url, Err(FULL.to_owned()), now_ms);
        text = old.text()?;
    }
    if text.len() > MAX_CACHE_BYTES {
        return Err(ModelsError::TooLarge);
    }
    replace_file(path, &text).map_err(ModelsError::Write)
}
