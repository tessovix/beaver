//! The live providers of the proxy: read from the files while the proxy runs. A request reads
//! only the memory.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::models::{Cache, Stamp, stamp};
use crate::providers::{MasterKey, ProviderFile, Snapshot, Store, check_master};

#[cfg(test)]
mod tests;

const GONE: &str = "the providers file is gone";

/// The result of one read of the files.
#[derive(Default)]
struct Seen {
    file: Option<ProviderFile>,
    master: Option<MasterKey>,
    problem: Option<String>,
    /// The model lists, if their file changed after the last read.
    models: Option<(Option<Stamp>, Cache)>,
}

/// The files of the providers, and the model lists if their stamp is not `known`.
fn read(store: &Store, known: Option<Stamp>) -> Seen {
    let path = store.models_path();
    let now = stamp(&path);
    let models = (now != known).then(|| {
        let cache = Cache::read(&path).unwrap_or_else(|error| {
            tracing::warn!(%error, "model lists not usable");
            Cache::default()
        });
        (now, cache)
    });
    Seen {
        models,
        ..read_providers(store)
    }
}

/// A missing or invalid provider file gives no file, so no Beaver key and no provider.
fn read_providers(store: &Store) -> Seen {
    let file = match store.read() {
        Ok(file) => file,
        Err(e) => {
            return Seen {
                problem: Some(e.to_string()),
                ..Seen::default()
            };
        }
    };
    let Some(saved) = file.as_ref().filter(|file| file.has_keys()) else {
        return Seen {
            file,
            ..Seen::default()
        };
    };
    let (master, problem) = match store.master() {
        Ok(master) => {
            let problem = check_master(saved, master.as_ref()).err();
            (master, problem.map(|e| e.to_string()))
        }
        Err(e) => (None, Some(e.to_string())),
    };
    Seen {
        file,
        master,
        problem,
        models: None,
    }
}

/// What the watcher remembers between two reads.
#[derive(Default)]
struct Reload {
    file: Option<ProviderFile>,
    master: Option<MasterKey>,
    /// A read found a file before.
    present: bool,
    stamp: Option<Stamp>,
    cache: Cache,
    logged: Option<String>,
}

impl Reload {
    /// A new snapshot if the files changed, and a problem to log one time.
    fn step(&mut self, seen: Seen) -> (Option<Snapshot>, Option<String>) {
        let gone = self.present && seen.file.is_none();
        let problem = seen.problem.or_else(|| gone.then(|| GONE.to_owned()));
        self.present |= seen.file.is_some();
        let warning = problem.clone().filter(|p| self.logged.as_ref() != Some(p));
        self.logged = problem;
        let mut new_lists = false;
        if let Some((stamp, cache)) = seen.models {
            new_lists = cache != self.cache;
            self.stamp = stamp;
            self.cache = cache;
        }
        if !new_lists && seen.file == self.file && seen.master == self.master {
            return (None, warning);
        }
        let snapshot = seen
            .file
            .as_ref()
            .map(|file| Snapshot::build(file, seen.master.as_ref()).with_models(&self.cache))
            .unwrap_or_default();
        self.file = seen.file;
        self.master = seen.master;
        (Some(snapshot), warning)
    }
}

fn warn(warning: Option<String>) {
    if let Some(reason) = warning {
        tracing::warn!(%reason, "saved providers not usable");
    }
}

/// The receiver of the saved providers. A task reads the files each `every` until the last
/// receiver is gone. With no store, there is no provider. Call it in a Tokio runtime.
pub fn watch_providers(store: Option<Store>, every: Duration) -> watch::Receiver<Arc<Snapshot>> {
    let Some(store) = store else {
        return watch::channel(Arc::default()).1;
    };
    let mut reload = Reload::default();
    let (first, warning) = reload.step(read(&store, None));
    warn(warning);
    let (sender, receiver) = watch::channel(Arc::new(first.unwrap_or_default()));
    let store = Arc::new(store);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                () = sender.closed() => break,
            }
            let files = Arc::clone(&store);
            let known = reload.stamp;
            let Ok(seen) = tokio::task::spawn_blocking(move || read(&files, known)).await else {
                // Fail closed: without a read, no saved key stays in use.
                tracing::warn!("the read of the providers file stopped");
                reload = Reload::default();
                sender.send_replace(Arc::default());
                continue;
            };
            let (snapshot, warning) = reload.step(seen);
            warn(warning);
            if let Some(snapshot) = snapshot {
                tracing::info!("saved providers changed");
                sender.send_replace(Arc::new(snapshot));
            }
        }
    });
    receiver
}
