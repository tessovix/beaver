#![allow(clippy::unwrap_used, reason = "test code")]

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use super::{Cache, MAX_CACHE_BYTES, ModelsError, record, stamp};
use crate::models::Model;

const BASE: &str = "https://a.example";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("beaver-models-{}", uuid::Uuid::new_v4())))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn models(id: &str) -> BTreeMap<String, Model> {
    BTreeMap::from([(id.to_owned(), Model::default())])
}

fn ids(list: &[&str]) -> HashSet<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn a_failed_try_keeps_the_last_good_list_of_the_same_address() {
    let mut cache = Cache::default();
    cache.record("p", BASE, Ok(models("m")), 1);
    cache.record("p", BASE, Err("no reply".to_owned()), 2);
    let list = cache.list("p", BASE).unwrap();
    assert_eq!((list.fetched_ms, list.attempted_ms), (Some(1), 2));
    assert_eq!(list.error.as_deref(), Some("no reply"));
    assert!(list.models.contains_key("m"));
    // A good try removes the error.
    cache.record("p", BASE, Ok(models("n")), 3);
    let list = cache.list("p", BASE).unwrap();
    assert!(list.error.is_none() && list.models.contains_key("n"));
}

#[test]
fn a_list_of_an_old_address_is_not_used() {
    let mut cache = Cache::default();
    cache.record("p", BASE, Ok(models("m")), 1);
    let new = "https://b.example";
    assert!(cache.list("p", new).is_none());
    cache.record("p", new, Err("no reply".to_owned()), 2);
    let list = cache.list("p", new).unwrap();
    assert!(list.models.is_empty() && list.fetched_ms.is_none());
    assert!(cache.list("p", BASE).is_none());
}

#[test]
fn the_file_is_private_and_drops_removed_providers() {
    let dir = TempDir::new();
    let path = dir.0.join("data/models.json");
    assert_eq!(Cache::read(&path).unwrap(), Cache::default());
    assert!(stamp(&path).is_none());
    let both = ids(&["p", "q"]);
    record(&path, &both, "p", BASE, Ok(models("m")), 1).unwrap();
    let first = stamp(&path).unwrap();
    record(&path, &both, "q", BASE, Ok(models("n")), 2).unwrap();
    assert_ne!(stamp(&path).unwrap(), first);
    let cache = Cache::read(&path).unwrap();
    assert!(cache.list("p", BASE).is_some() && cache.list("q", BASE).is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    record(&path, &ids(&["q"]), "q", BASE, Ok(models("n")), 3).unwrap();
    assert!(Cache::read(&path).unwrap().list("p", BASE).is_none());
    assert_eq!(std::fs::read_dir(dir.0.join("data")).unwrap().count(), 1);
}

#[test]
fn a_broken_or_large_file_gives_an_error_and_a_write_replaces_it() {
    let dir = TempDir::new();
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("models.json");
    std::fs::write(&path, "{").unwrap();
    assert!(matches!(Cache::read(&path), Err(ModelsError::Invalid)));
    std::fs::write(&path, " ".repeat(MAX_CACHE_BYTES + 1)).unwrap();
    assert!(matches!(Cache::read(&path), Err(ModelsError::TooLarge)));
    record(&path, &ids(&["p"]), "p", BASE, Ok(models("m")), 1).unwrap();
    assert!(Cache::read(&path).unwrap().list("p", BASE).is_some());
}

#[test]
fn a_list_that_does_not_fit_is_an_error_of_that_provider() {
    let dir = TempDir::new();
    let path = dir.0.join("models.json");
    let known = ids(&["p"]);
    record(&path, &known, "p", BASE, Ok(models("m")), 1).unwrap();
    let huge = models(&"x".repeat(MAX_CACHE_BYTES));
    record(&path, &known, "p", BASE, Ok(huge), 2).unwrap();
    let cache = Cache::read(&path).unwrap();
    let list = cache.list("p", BASE).unwrap();
    assert!(list.models.contains_key("m") && list.error.is_some());
    assert_eq!(list.attempted_ms, 2);
}
