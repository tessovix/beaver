//! The shared pauses of the proxy, and the writes of the files. A write runs on a blocking
//! task. A request does not wait for it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::file;
use super::pauses::Pauses;
use crate::providers::{Candidate, OffCause, OffReason, Store};
use crate::serve::now_ms;

#[cfg(test)]
mod tests;

/// The pause after a 402, and after a 401 that turns no key off.
const ERROR_PAUSE_MS: u64 = 3_600_000;
/// The longest `Retry-After` of Beaver.
const MAX_WAIT_SECONDS: u64 = 24 * 3600;

/// The pauses of the keys. No lock stays across an `.await`.
pub(in crate::serve) struct Keeper {
    pauses: Mutex<Pauses>,
    /// Where the changes go. `None`: they stay in memory.
    store: Option<Arc<Store>>,
    /// Lets one write of the state file run at a time.
    writes: Mutex<()>,
}

fn background(job: impl FnOnce() + Send + 'static) {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(job)),
        Err(_) => job(),
    }
}

impl Keeper {
    /// A keeper with no pause.
    pub(in crate::serve) fn new(store: Option<Arc<Store>>) -> Arc<Self> {
        Arc::new(Self {
            pauses: Mutex::default(),
            store,
            writes: Mutex::default(),
        })
    }

    fn pauses(&self) -> MutexGuard<'_, Pauses> {
        // Each change of the map is complete, also after a panic.
        self.pauses.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The first key of a request. The error is the number of seconds until a key is free.
    pub(in crate::serve) fn first(&self, keys: &[Candidate], now_ms: u64) -> Result<usize, u64> {
        let pauses = self.pauses();
        pauses.next(keys, 0, now_ms).ok_or_else(|| {
            let free = pauses.first_free(keys, now_ms).unwrap_or(now_ms);
            let seconds = free.saturating_sub(now_ms).div_ceil(1000);
            seconds.clamp(1, MAX_WAIT_SECONDS)
        })
    }

    /// The first usable key at `from` or later.
    pub(super) fn next(&self, keys: &[Candidate], from: usize, now_ms: u64) -> Option<usize> {
        self.pauses().next(keys, from, now_ms)
    }

    /// A 429.
    pub(super) fn limit(self: &Arc<Self>, id: &str, retry_after_ms: Option<u64>, now_ms: u64) {
        if self.pauses().limit(id, retry_after_ms, now_ms) {
            self.save(now_ms);
        }
    }

    /// A pause of one hour after a key error.
    pub(super) fn pause(self: &Arc<Self>, id: &str, status: u16, now_ms: u64) {
        if self.pauses().pause(id, status, ERROR_PAUSE_MS, now_ms) {
            self.save(now_ms);
        }
    }

    /// A success. It writes only if it ends a pause.
    pub(super) fn accept(self: &Arc<Self>, id: &str, now_ms: u64) {
        if self.pauses().accept(id) {
            self.save(now_ms);
        }
    }

    /// Stops the use of a key at once, then saves that in the provider file.
    pub(super) fn turn_off(
        self: &Arc<Self>,
        provider: &str,
        key: &Candidate,
        cause: OffCause,
        now_ms: u64,
    ) {
        self.pauses().turn_off(key);
        tracing::warn!(%provider, key = %key.id, ?cause, "key turned off");
        let Some(store) = self.store.clone() else {
            return;
        };
        let keeper = Arc::clone(self);
        let (provider, id) = (provider.to_owned(), key.id.clone());
        let ciphertext = key.ciphertext.clone();
        let reason = OffReason {
            cause,
            at_ms: now_ms,
        };
        background(
            move || match store.turn_off(&provider, &id, &ciphertext, reason) {
                Ok(_) => keeper.pauses().saved_off(&id, crate::serve::now_ms()),
                // The error holds no key and no file content.
                Err(error) => {
                    tracing::warn!(%provider, key = %id, %error, "cannot save that a key is off");
                }
            },
        );
    }

    /// Writes the state file, if there is a place for it.
    fn save(self: &Arc<Self>, now_ms: u64) {
        let Some(path) = self.store.as_ref().map(|store| store.key_state_path()) else {
            return;
        };
        let keeper = Arc::clone(self);
        background(move || {
            let _one = keeper.writes.lock().unwrap_or_else(PoisonError::into_inner);
            // The copy comes after the lock, so the last write has the last state.
            let shown = keeper.pauses().shown(now_ms);
            if let Err(error) = file::write(&path, &shown) {
                tracing::warn!(%error, "cannot write the state of the keys");
            }
        });
    }
}

/// The keys of one request that got 401. A later success turns them off. Without one, each
/// gets a pause when the request ends, also if the client goes away.
pub(super) struct Refused<'a> {
    keeper: &'a Arc<Keeper>,
    provider: &'a str,
    keys: Vec<&'a Candidate>,
}

impl<'a> Refused<'a> {
    pub(super) fn new(keeper: &'a Arc<Keeper>, provider: &'a str) -> Self {
        Self {
            keeper,
            provider,
            keys: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, key: &'a Candidate) {
        self.keys.push(key);
    }

    /// A later key is accepted, so the setting of the header is correct and these keys are not.
    pub(super) fn accepted(mut self) {
        for key in std::mem::take(&mut self.keys) {
            let cause = OffCause::Unauthorized;
            self.keeper.turn_off(self.provider, key, cause, now_ms());
        }
    }
}

impl Drop for Refused<'_> {
    fn drop(&mut self) {
        for key in &self.keys {
            self.keeper.pause(&key.id, 401, now_ms());
        }
    }
}
