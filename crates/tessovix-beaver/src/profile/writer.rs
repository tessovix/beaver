//! The single writer thread that appends profile rows as JSONL.

use std::collections::HashSet;
use std::io::Write as _;
use std::path::Path;

use tokio::sync::mpsc;

use super::{QUEUE_CAP, Row, SEEN_CAP};

/// Starts the single writer thread; rows sent on the returned channel are appended to `path`
/// as JSONL. The thread exits when all senders are dropped.
pub fn spawn_writer(path: &Path) -> std::io::Result<mpsc::Sender<Row>> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let (tx, mut rx) = mpsc::channel::<Row>(QUEUE_CAP);
    std::thread::spawn(move || {
        let mut seen = SeenSessions::default();
        while let Some(mut row) = rx.blocking_recv() {
            row.first_in_session = seen.first(&row.session);
            let Ok(mut line) = serde_json::to_string(&row) else {
                continue;
            };
            line.push('\n');
            if let Err(e) = file.write_all(line.as_bytes()).and_then(|()| file.flush()) {
                tracing::warn!(error = %e, "cannot write profile row");
            }
        }
    });
    Ok(tx)
}

/// Bounded set of session hashes already seen by the writer.
#[derive(Default)]
pub(super) struct SeenSessions(pub(super) HashSet<String>);

impl SeenSessions {
    pub(super) fn first(&mut self, session: &str) -> bool {
        if self.0.contains(session) {
            return false;
        }
        if self.0.len() >= SEEN_CAP {
            self.0.clear();
        }
        self.0.insert(session.to_owned());
        true
    }
}
