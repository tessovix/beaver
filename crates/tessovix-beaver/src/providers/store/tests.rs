#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;

use serde_json::{Value, json};

use super::Store;
use crate::providers::{Change, OffCause, OffReason, ProviderError};

const KEY: &str = "sk-test-0123456789abcdef";
const REASON: OffReason = OffReason {
    cause: OffCause::Unauthorized,
    at_ms: 5,
};

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-store-{}", uuid::Uuid::new_v4()));
        Self(dir)
    }

    fn store(&self) -> Store {
        self.with(None)
    }

    fn with(&self, variable: Option<&str>) -> Store {
        let variable = variable.map(Into::into);
        Store::new(&self.0.join("config"), &self.0.join("data"), variable)
    }

    fn file(&self) -> PathBuf {
        self.0.join("config/providers.json")
    }

    fn master(&self) -> PathBuf {
        self.0.join("data/master.key")
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn change(value: Value) -> Change {
    serde_json::from_value(value).unwrap()
}

fn add_provider() -> Change {
    change(json!({"action": "add_provider", "name": "Example",
        "base_url": "https://api.example.com"}))
}

fn add_key(id: &str) -> Change {
    change(json!({"action": "add_key", "provider": id, "name": "main", "key": KEY}))
}

/// One provider with one key, and the provider id.
fn saved(store: &Store) -> String {
    store.change(add_provider()).unwrap();
    let id = store.read().unwrap().unwrap().providers[0].id.clone();
    store.change(add_key(&id)).unwrap();
    id
}

#[test]
fn the_first_key_makes_a_master_key_and_the_file_has_no_plain_key() {
    let home = Home::new();
    let store = home.store();
    assert!(store.read().unwrap().is_none());
    store.change(add_provider()).unwrap();
    assert!(!home.master().exists());
    let id = store.read().unwrap().unwrap().providers[0].id.clone();
    store.change(add_key(&id)).unwrap();
    assert_eq!(std::fs::read(home.master()).unwrap().len(), 32);
    assert!(!home.text().contains(KEY));
    let file = store.read().unwrap().unwrap();
    let provider = &file.providers[0];
    let master = store.master().unwrap().unwrap();
    assert!(provider.readable(&provider.keys[0], &master));
    // A second key uses the same master key.
    let first = std::fs::read(home.master()).unwrap();
    store.change(add_key(&id)).unwrap();
    assert_eq!(std::fs::read(home.master()).unwrap(), first);
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_files() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = Home::new();
    let mode = |path: PathBuf| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    // A config directory that is open to other users becomes private.
    std::fs::create_dir_all(home.0.join("config")).unwrap();
    let open = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(home.0.join("config"), open).unwrap();
    saved(&home.store());
    assert_eq!(mode(home.0.join("config")), 0o700);
    assert_eq!(mode(home.file()), 0o600);
    assert_eq!(mode(home.0.join("data")), 0o700);
    assert_eq!(mode(home.master()), 0o600);
    assert_eq!(mode(home.0.join("config/providers.lock")), 0o600);
    // The two files, and no temporary file.
    assert_eq!(std::fs::read_dir(home.0.join("config")).unwrap().count(), 2);
}

#[test]
fn a_missing_or_wrong_master_key_permits_only_a_removal() {
    let wrong = [9u8; 32];
    for replacement in [None, Some(wrong.as_slice()), Some(b"short".as_slice())] {
        let home = Home::new();
        let store = home.store();
        let id = saved(&store);
        let before = home.text();
        std::fs::remove_file(home.master()).unwrap();
        if let Some(bytes) = replacement {
            std::fs::write(home.master(), bytes).unwrap();
        }
        let select = change(json!({"action": "select", "api": "chat", "provider": id}));
        for refused in [add_key(&id), add_provider(), select] {
            assert!(matches!(
                store.change(refused),
                Err(ProviderError::MasterMissing
                    | ProviderError::MasterWrong
                    | ProviderError::MasterFile)
            ));
        }
        assert!(store.new_beaver_key().is_err());
        assert_eq!(home.text(), before);
        // No new master key replaces the old one.
        assert_eq!(std::fs::read(home.master()).ok().as_deref(), replacement);
        let remove = change(json!({"action": "remove_provider", "id": id}));
        store.change(remove).unwrap();
        assert_eq!(std::fs::read(home.master()).ok().as_deref(), replacement);
    }
}

#[test]
fn after_the_removal_of_all_keys_a_new_master_key_is_permitted() {
    let home = Home::new();
    let store = home.store();
    let id = saved(&store);
    std::fs::remove_file(home.master()).unwrap();
    let key_id = store.read().unwrap().unwrap().providers[0].keys[0]
        .id
        .clone();
    let remove = json!({"action": "remove_key", "provider": id, "key_id": key_id});
    store.change(change(remove)).unwrap();
    store.change(add_key(&id)).unwrap();
    assert!(home.master().exists());
}

#[test]
fn the_variable_replaces_the_file_and_a_bad_value_is_an_error() {
    let home = Home::new();
    let variable = "1f".repeat(32);
    saved(&home.with(Some(&variable)));
    assert!(!home.master().exists());
    // Without the variable, there is no master key.
    assert!(home.store().new_beaver_key().is_err());
    assert!(home.with(Some(&variable)).new_beaver_key().is_ok());
    let before = home.text();
    for bad in ["1f", "not hex", &"2e".repeat(32)] {
        let error = home.with(Some(bad)).new_beaver_key().unwrap_err();
        assert!(!error.to_string().contains(bad), "{error}");
    }
    assert_eq!(home.text(), before);
    // A bad value also stops the first key. An empty value counts as no variable.
    let fresh = Home::new();
    let error = fresh.with(Some("zz")).change(add_provider()).unwrap_err();
    assert!(matches!(error, ProviderError::MasterVariable));
    assert!(!fresh.file().exists());
    saved(&fresh.with(Some("")));
}

#[test]
fn an_invalid_file_is_never_replaced() {
    let home = Home::new();
    let store = home.store();
    std::fs::create_dir_all(home.0.join("config")).unwrap();
    let large = " ".repeat(256 * 1024 + 1);
    for text in ["", "{", "{\"version\": 1}", large.as_str()] {
        std::fs::write(home.file(), text).unwrap();
        assert!(store.read().is_err());
        assert!(store.change(add_provider()).is_err());
        assert!(store.new_beaver_key().is_err());
        assert_eq!(home.text(), text);
    }
}

#[test]
fn a_new_beaver_key_saves_only_its_hash() {
    let home = Home::new();
    let store = home.store();
    let first = store.new_beaver_key().unwrap();
    let hash = store.read().unwrap().unwrap().beaver_key_sha256.unwrap();
    assert!(!home.text().contains(&first[7..]));
    let second = store.new_beaver_key().unwrap();
    assert_ne!(first, second);
    assert_ne!(store.read().unwrap().unwrap().beaver_key_sha256, Some(hash));
}

#[test]
fn a_change_that_makes_the_file_too_large_writes_nothing() {
    let home = Home::new();
    let store = home.store();
    let long = "k".repeat(512);
    let mut result = Ok(());
    // 8 providers with 32 long keys are more than 256 KiB.
    'full: for _ in 0..8 {
        store.change(add_provider()).unwrap();
        let file = store.read().unwrap().unwrap();
        let id = &file.providers.last().unwrap().id;
        for _ in 0..32 {
            let add = json!({"action": "add_key", "provider": id, "name": "n", "key": long});
            result = store.change(change(add));
            if result.is_err() {
                break 'full;
            }
        }
    }
    assert!(matches!(result, Err(ProviderError::TooLarge)));
    assert!(home.text().len() <= 256 * 1024);
    assert!(store.read().is_ok());
}

#[test]
fn changes_at_the_same_time_do_not_lose_a_write() {
    let home = Home::new();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..5 {
                    home.store().change(add_provider()).unwrap();
                }
            });
        }
        scope.spawn(|| home.store().new_beaver_key().unwrap());
    });
    let file = home.store().read().unwrap().unwrap();
    assert_eq!(file.providers.len(), 20);
    assert!(file.beaver_key_sha256.is_some());
}

#[test]
fn the_proxy_turns_a_key_off_only_while_it_is_the_same() {
    let home = Home::new();
    let store = home.store();
    assert!(!store.turn_off("p", "k", "00", REASON).unwrap());
    assert!(!home.file().exists());
    let id = saved(&store);
    let key = store.read().unwrap().unwrap().providers[0].keys[0].clone();
    let before = home.text();
    assert!(!store.turn_off(&id, &key.id, "00", REASON).unwrap());
    assert_eq!(home.text(), before);
    // A wrong master key does not stop it.
    std::fs::remove_file(home.master()).unwrap();
    assert!(
        store
            .turn_off(&id, &key.id, &key.ciphertext, REASON)
            .unwrap()
    );
    let off = store.read().unwrap().unwrap().providers[0].keys[0].clone();
    assert_eq!((off.enabled, off.off_reason), (false, Some(REASON)));
}
