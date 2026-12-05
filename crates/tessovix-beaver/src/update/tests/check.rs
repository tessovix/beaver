//! The tests of the daily check and of the download address.

#![allow(clippy::unwrap_used, reason = "test code")]

use super::*;
use crate::update::check::{check_due, is_due, read_state};
use crate::update::http::{DEFAULT_BASE, base_url};

const HOUR: i64 = 3600;

#[test]
fn only_linux_x86_64_has_an_asset() {
    assert_eq!(asset_for("linux", "x86_64"), Some(ASSET));
    assert_eq!(asset_for("linux", "aarch64"), None);
    assert_eq!(asset_for("windows", "x86_64"), None);
    assert_eq!(asset_for("macos", "aarch64"), None);
}

#[test]
fn the_check_is_due_after_24_hours() {
    let now = 1_000_000;
    assert!(is_due(None, now));
    assert!(!is_due(Some(now), now));
    assert!(!is_due(Some(now - 23 * HOUR), now));
    assert!(is_due(Some(now - 24 * HOUR), now));
    assert!(is_due(Some(now - 100 * HOUR), now));
    // The clock went back: the saved time is in the future.
    assert!(is_due(Some(now + HOUR), now));
    // Bad data: a negative time, and times that overflow a subtraction.
    assert!(is_due(Some(i64::MIN), now));
    assert!(is_due(Some(-1), now));
    assert!(is_due(Some(i64::MAX), now));
    assert!(is_due(Some(0), i64::MAX));
    assert!(is_due(Some(now), i64::MAX));
    assert!(!is_due(Some(i64::MAX), i64::MAX));
}

#[test]
fn a_bad_state_file_means_check_now() {
    let dir = TempDir::new();
    let path = dir.0.join("update-check.json");
    assert_eq!(read_state(&path), None);
    for text in ["", "not json", "{\"checked_at\": \"x\"}", "{}"] {
        std::fs::write(&path, text).unwrap();
        assert_eq!(read_state(&path), None, "{text:?}");
    }
    std::fs::write(&path, "x".repeat(5000)).unwrap();
    assert_eq!(read_state(&path), None);
}

#[test]
fn a_due_check_runs_once_and_saves_the_time_first() {
    let dir = TempDir::new();
    let path = dir.0.join("update-check.json");
    let failed = check_due(&path, 5000, || Err(UpdateError::Mismatch));
    assert!(failed.is_err());
    assert_eq!(read_state(&path), Some(5000));
    let skipped = check_due(&path, 5000 + HOUR, || panic!("not due"));
    assert_eq!(skipped.unwrap(), Outcome::UpToDate);
    let again = check_due(&path, 5000 + 24 * HOUR, || Ok(Outcome::Updated));
    assert_eq!(again.unwrap(), Outcome::Updated);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn the_base_url_accepts_only_the_local_machine() {
    assert_eq!(base_url(None).unwrap(), DEFAULT_BASE);
    assert_eq!(base_url(Some("")).unwrap(), DEFAULT_BASE);
    assert_eq!(
        base_url(Some("http://127.0.0.1:8000/")).unwrap(),
        "http://127.0.0.1:8000"
    );
    assert!(base_url(Some("http://127.0.0.1")).is_ok());
    assert!(base_url(Some("http://localhost:9/x")).is_ok());
    for bad in [
        "https://example.com/dl",
        "https://127.0.0.1",
        "http://example.com",
        "http://127.0.0.1.example.com",
        "http://localhost.example.com/",
        "http://127.0.0.1@example.com/",
        "ftp://127.0.0.1",
        "http://127.0.0.1/?a=b",
        "http://user:pw@127.0.0.1",
        "file:///etc",
        "not a url",
    ] {
        assert!(
            matches!(base_url(Some(bad)), Err(UpdateError::BadBase)),
            "{bad}"
        );
    }
}
