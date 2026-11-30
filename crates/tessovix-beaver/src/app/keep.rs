//! The save of the meter hours while the proxy runs.

use std::time::Duration;

use crate::meter;
use crate::paths::data_dir;

#[cfg(test)]
mod tests;

/// The first save is after the start of the proxy.
const FIRST: Duration = Duration::from_secs(5);
const EVERY: Duration = Duration::from_secs(3600);

/// Starts a task that saves the hours soon, then each hour. It does not delay the proxy. Call it
/// in a Tokio runtime. With no data directory, it does nothing.
pub(super) fn spawn_history_save() {
    if let Some(dir) = data_dir() {
        tokio::spawn(repeat(FIRST, EVERY, move || meter::save_history(&dir)));
    }
}

/// Runs `work` after `first`, then again each time `every` after its end. The work can block.
async fn repeat(first: Duration, every: Duration, work: impl Fn() + Clone + Send + 'static) {
    tokio::time::sleep(first).await;
    loop {
        // A panic ends only this save. The next save starts after the same wait.
        if tokio::task::spawn_blocking(work.clone()).await.is_err() {
            tracing::warn!("the save of the meter hours stopped with an error");
        }
        tokio::time::sleep(every).await;
    }
}
