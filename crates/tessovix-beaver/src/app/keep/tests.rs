//! The times of the repeated work.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use tokio::sync::mpsc;
use tokio::time::timeout;

use super::*;

const WAIT: Duration = Duration::from_secs(10);
const SHORT: Duration = Duration::from_millis(10);

#[tokio::test]
async fn the_work_runs_at_the_start_and_again_after_the_interval() {
    let (sender, mut runs) = mpsc::unbounded_channel();
    let interval = Duration::from_millis(200);
    let started = std::time::Instant::now();
    let task = tokio::spawn(repeat(SHORT, interval, move || {
        sender.send(()).ok();
    }));
    timeout(WAIT, runs.recv()).await.unwrap().unwrap();
    timeout(WAIT, runs.recv()).await.unwrap().unwrap();
    assert!(started.elapsed() >= SHORT + interval);
    task.abort();
}

#[tokio::test]
async fn the_next_run_waits_for_the_interval() {
    let (sender, mut runs) = mpsc::unbounded_channel();
    let task = tokio::spawn(repeat(SHORT, EVERY, move || {
        sender.send(()).ok();
    }));
    timeout(WAIT, runs.recv()).await.unwrap().unwrap();
    assert!(timeout(SHORT * 10, runs.recv()).await.is_err());
    task.abort();
}

#[tokio::test]
async fn a_failed_run_does_not_stop_the_next_runs() {
    let count = Arc::new(AtomicU32::new(0));
    let (sender, mut runs) = mpsc::unbounded_channel();
    let task = tokio::spawn(repeat(SHORT, SHORT, move || {
        let run = count.fetch_add(1, Ordering::SeqCst);
        assert!(run > 0, "the first run fails");
        sender.send(run).ok();
    }));
    assert_eq!(timeout(WAIT, runs.recv()).await.unwrap(), Some(1));
    task.abort();
}
