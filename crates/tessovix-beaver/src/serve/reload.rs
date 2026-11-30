//! The live local model: fixed by flags, or read from the settings file while the proxy runs.

use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::watch;

use super::LocalBackend;
use crate::settings::{Settings, SettingsError};

#[cfg(test)]
mod tests;

/// Time between two reads of the settings file.
pub(super) const RELOAD_EVERY: Duration = Duration::from_secs(2);

/// Where the local model setting comes from.
#[derive(Debug)]
pub enum LocalSource {
    /// A value that does not change, from the command line.
    Fixed(Option<LocalBackend>),
    /// The settings file at this path. A change in the file changes the value.
    File(PathBuf),
}

/// What the watcher does after one read of the file.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Send(Option<LocalBackend>),
    Keep,
    /// Keep the value, and log this reason.
    Warn(String),
}

/// What the watcher remembers between two reads.
struct Reload {
    /// The file was there at a good read.
    present: bool,
    warned: bool,
}

impl Reload {
    fn new(present: bool) -> Self {
        Self {
            present,
            warned: false,
        }
    }

    /// Decides what to do. A missing or invalid file keeps the last good value.
    fn step(
        &mut self,
        current: &Option<LocalBackend>,
        read: Result<Option<Settings>, SettingsError>,
    ) -> Step {
        let local = read.and_then(|file| file.map(|s| s.local_backend()).transpose());
        let problem = match local {
            Ok(Some(local)) => {
                self.present = true;
                self.warned = false;
                return if local == *current {
                    Step::Keep
                } else {
                    Step::Send(local)
                };
            }
            Ok(None) if !self.present => return Step::Keep,
            Ok(None) => "the settings file is gone".to_owned(),
            Err(e) => e.to_string(),
        };
        if std::mem::replace(&mut self.warned, true) {
            Step::Keep
        } else {
            Step::Warn(problem)
        }
    }
}

/// The receiver of the local model. For a file, a task reads it each `every` until the last
/// receiver is gone. Fails if the file is there and is not valid.
pub(super) fn watch_local(
    source: LocalSource,
    every: Duration,
) -> Result<watch::Receiver<Option<LocalBackend>>, SettingsError> {
    let path = match source {
        LocalSource::Fixed(local) => return Ok(watch::channel(local).1),
        LocalSource::File(path) => path,
    };
    let start = Settings::read(&path)?;
    let mut reload = Reload::new(start.is_some());
    let local = start.unwrap_or_default().local_backend()?;
    let (sender, receiver) = watch::channel(local);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                () = sender.closed() => break,
            }
            let file = path.clone();
            let Ok(read) = tokio::task::spawn_blocking(move || Settings::read(&file)).await else {
                tracing::warn!("the read of the settings file stopped");
                continue;
            };
            // The borrow ends here, before the send.
            let step = reload.step(&sender.borrow(), read);
            match step {
                Step::Send(local) => {
                    let model = local.as_ref().map(LocalBackend::model);
                    tracing::info!(?model, "local model changed");
                    sender.send_replace(local);
                }
                Step::Keep => {}
                Step::Warn(reason) => {
                    tracing::warn!(%reason, "settings not read; the last local model stays");
                }
            }
        }
    });
    Ok(receiver)
}
