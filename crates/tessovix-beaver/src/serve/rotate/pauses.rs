//! The keys that the proxy does not use for a time, in its memory. Pure: the caller gives the
//! time.

use std::collections::{BTreeMap, HashMap};

use super::Pause;
use crate::providers::Candidate;

#[cfg(test)]
mod tests;

/// 32 providers with 32 keys.
const MAX_ENTRIES: usize = 32 * 32;
/// The pause after the first 429 with no time of the provider. Each further one doubles it.
const FIRST_BACKOFF_MS: u64 = 60_000;
const MAX_BACKOFF_MS: u64 = 600_000;
/// After a save, the proxy reads the new file before the end of this time.
const OFF_SAVED_MS: u64 = 10_000;

/// A key that Beaver turned off. The proxy can have the old file for some seconds.
struct Off {
    ciphertext: String,
    until_ms: u64,
}

#[derive(Default)]
struct Entry {
    /// The end of the pause. Zero: no pause.
    until_ms: u64,
    /// The status that started the pause.
    status: u16,
    /// The 429 replies after the last success. Replies during a pause do not count.
    limits: u32,
    off: Option<Off>,
}

impl Entry {
    /// The time after which nothing holds the key out.
    fn end_ms(&self) -> u64 {
        let off = self.off.as_ref().map_or(0, |off| off.until_ms);
        self.until_ms.max(off)
    }
}

/// The state of each key that had an error, by its id.
#[derive(Default)]
pub(super) struct Pauses {
    keys: HashMap<String, Entry>,
}

impl Pauses {
    /// The entry of `id`. A full map drops the entry that ends first.
    fn entry(&mut self, id: &str) -> &mut Entry {
        if self.keys.len() >= MAX_ENTRIES && !self.keys.contains_key(id) {
            let oldest = self.keys.iter().min_by_key(|(_, entry)| entry.end_ms());
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                self.keys.remove(&oldest);
            }
        }
        self.keys.entry(id.to_owned()).or_default()
    }

    /// The time at which the proxy can use `key` again. `None`: it can use the key now.
    fn free_at(&self, key: &Candidate, now_ms: u64) -> Option<u64> {
        let entry = self.keys.get(&key.id)?;
        let off = entry.off.as_ref();
        let off = off.filter(|off| off.ciphertext == key.ciphertext);
        let until = entry.until_ms.max(off.map_or(0, |off| off.until_ms));
        (until > now_ms).then_some(until)
    }

    /// The first key at `from` or later that the proxy can use now.
    pub(super) fn next(&self, keys: &[Candidate], from: usize, now_ms: u64) -> Option<usize> {
        let mut later = keys.iter().enumerate().skip(from);
        let found = later.find(|(_, key)| self.free_at(key, now_ms).is_none());
        found.map(|(index, _)| index)
    }

    /// The first time at which one of `keys` is free again.
    pub(super) fn first_free(&self, keys: &[Candidate], now_ms: u64) -> Option<u64> {
        let times = keys.iter().filter_map(|key| self.free_at(key, now_ms));
        times.min()
    }

    /// Pauses a key for `wait_ms`. A longer pause stays. True if a pause started or became
    /// longer.
    pub(super) fn pause(&mut self, id: &str, status: u16, wait_ms: u64, now_ms: u64) -> bool {
        let entry = self.entry(id);
        let until = now_ms.saturating_add(wait_ms);
        let longer = wait_ms > 0 && until > entry.until_ms;
        if longer {
            entry.until_ms = until;
            entry.status = status;
        }
        longer
    }

    /// A 429. `retry_after_ms` is the wait that the provider gave. It counts only if the key
    /// is not in a pause, so the replies to parallel requests count one time.
    pub(super) fn limit(&mut self, id: &str, retry_after_ms: Option<u64>, now_ms: u64) -> bool {
        let entry = self.entry(id);
        if entry.until_ms <= now_ms {
            entry.limits = entry.limits.saturating_add(1);
        }
        // The shift stays small, so it cannot lose a bit.
        let doubled = FIRST_BACKOFF_MS << entry.limits.saturating_sub(1).min(10);
        let wait = retry_after_ms.unwrap_or(doubled.min(MAX_BACKOFF_MS));
        self.pause(id, 429, wait, now_ms)
    }

    /// A success of a key: its pause and its count end. True if it had a pause.
    pub(super) fn accept(&mut self, id: &str) -> bool {
        let Some(entry) = self.keys.get_mut(id) else {
            return false;
        };
        let paused = entry.until_ms > 0;
        entry.until_ms = 0;
        entry.limits = 0;
        if entry.off.is_none() {
            self.keys.remove(id);
        }
        paused
    }

    /// Holds a key out at once, before the file has the change. If Beaver cannot save the
    /// change, the key stays out until the proxy stops.
    pub(super) fn turn_off(&mut self, key: &Candidate) {
        self.entry(&key.id).off = Some(Off {
            ciphertext: key.ciphertext.clone(),
            until_ms: u64::MAX,
        });
    }

    /// The file has the change, so the new file decides soon.
    pub(super) fn saved_off(&mut self, id: &str, now_ms: u64) {
        if let Some(off) = self.keys.get_mut(id).and_then(|e| e.off.as_mut()) {
            off.until_ms = now_ms.saturating_add(OFF_SAVED_MS);
        }
    }

    /// Each pause that did not end, for the page.
    pub(super) fn shown(&self, now_ms: u64) -> BTreeMap<String, Pause> {
        let paused = self.keys.iter().filter(|(_, e)| e.until_ms > now_ms);
        paused
            .map(|(id, entry)| {
                let pause = Pause {
                    until_ms: entry.until_ms,
                    status: entry.status,
                };
                (id.clone(), pause)
            })
            .collect()
    }
}
