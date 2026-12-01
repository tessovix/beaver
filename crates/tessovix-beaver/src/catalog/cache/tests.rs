#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;

use super::{Cache, CacheError, DUE_MS, GAP_MS, MAX_FILE_BYTES, claim, record};
use crate::catalog::testkit::{Signer, small};
use crate::catalog::{FetchError, Reply};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let name = format!("beaver-catalog-{}", uuid::Uuid::new_v4());
        Self(std::env::temp_dir().join(name))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn reply(signer: &Signer, version: &str) -> Reply {
    let body = small(version);
    let signature = Some(signer.sign(&body));
    Reply { body, signature }
}

fn version(cache: &Cache) -> Option<&str> {
    cache.catalog.as_ref().map(|c| c.version.as_str())
}

#[test]
fn a_good_try_saves_a_private_file() {
    let dir = TempDir::new();
    let path = dir.0.join("data/catalog.json");
    let signer = Signer::new();
    assert_eq!(Cache::read(&path).unwrap(), Cache::default());
    record(&path, Ok(reply(&signer, "2026.11.30")), &signer.public(), 7).unwrap();
    let cache = Cache::read(&path).unwrap();
    assert_eq!(version(&cache), Some("2026.11.30"));
    assert_eq!(
        (cache.attempted_ms, cache.fetched_ms, cache.error),
        (Some(7), Some(7), None)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(std::fs::read_dir(dir.0.join("data")).unwrap().count(), 1);
}

#[test]
fn a_failed_try_keeps_the_last_good_catalog() {
    let dir = TempDir::new();
    let path = dir.0.join("catalog.json");
    let signer = Signer::new();
    let key = signer.public();
    record(&path, Ok(reply(&signer, "2026.11.30")), &key, 1).unwrap();
    let good = Cache::read(&path).unwrap();
    let forged = reply(&Signer::new(), "2026.12.31");
    // An old version is a rollback.
    let old = reply(&signer, "2026.10.01");
    for (now, result, word) in [
        (2, Err(FetchError::Status(500)), "500"),
        (3, Ok(forged), "signature"),
        (4, Ok(old), "old"),
    ] {
        record(&path, result, &key, now).unwrap();
        let cache = Cache::read(&path).unwrap();
        assert_eq!(cache.catalog, good.catalog);
        assert_eq!((cache.attempted_ms, cache.fetched_ms), (Some(now), Some(1)));
        assert!(cache.error.unwrap().contains(word), "{word}");
    }
    record(&path, Ok(reply(&signer, "2026.12.31")), &key, 5).unwrap();
    let cache = Cache::read(&path).unwrap();
    assert_eq!(version(&cache), Some("2026.12.31"));
    assert_eq!(cache.error, None);
}

#[test]
fn a_try_is_due_after_one_day_and_permitted_after_one_minute() {
    let dir = TempDir::new();
    let path = dir.0.join("catalog.json");
    assert!(Cache::default().is_due(0));
    let start = 10 * DUE_MS;
    assert!(claim(&path, start).unwrap());
    assert!(!claim(&path, start).unwrap());
    assert!(!claim(&path, start + GAP_MS - 1).unwrap());
    let cache = Cache::read(&path).unwrap();
    assert!(!cache.is_due(start + DUE_MS - 1));
    assert!(cache.is_due(start + DUE_MS));
    // A clock that went back does not stop the tries.
    assert!(cache.is_due(start - 1));
    assert!(claim(&path, start + GAP_MS).unwrap());
    assert_eq!(
        Cache::read(&path).unwrap().attempted_ms,
        Some(start + GAP_MS)
    );
    assert!(claim(&path, start).unwrap());
}

#[test]
fn a_claim_keeps_the_catalog() {
    let dir = TempDir::new();
    let path = dir.0.join("catalog.json");
    let signer = Signer::new();
    record(&path, Ok(reply(&signer, "2026.11.30")), &signer.public(), 1).unwrap();
    assert!(claim(&path, 1 + GAP_MS).unwrap());
    let cache = Cache::read(&path).unwrap();
    assert_eq!(version(&cache), Some("2026.11.30"));
    assert_eq!(cache.fetched_ms, Some(1));
}

#[test]
fn a_broken_or_large_file_gives_an_error_and_a_write_replaces_it() {
    let dir = TempDir::new();
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("catalog.json");
    std::fs::write(&path, "{").unwrap();
    assert!(matches!(Cache::read(&path), Err(CacheError::Invalid)));
    std::fs::write(&path, " ".repeat(MAX_FILE_BYTES + 1)).unwrap();
    assert!(matches!(Cache::read(&path), Err(CacheError::TooLarge)));
    assert!(claim(&path, 1).unwrap());
    assert_eq!(Cache::read(&path).unwrap().attempted_ms, Some(1));
}

#[test]
fn a_claim_fails_if_the_file_cannot_be_written() {
    let dir = TempDir::new();
    std::fs::create_dir_all(&dir.0).unwrap();
    let blocker = dir.0.join("file");
    std::fs::write(&blocker, "x").unwrap();
    assert!(claim(&blocker.join("catalog.json"), 1).is_err());
}
