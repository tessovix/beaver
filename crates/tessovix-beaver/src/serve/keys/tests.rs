use super::{GONE, Reload, Seen};
use crate::models::Cache;
use crate::providers::ProviderFile;

fn with_file() -> Seen {
    Seen {
        file: Some(ProviderFile {
            beaver_key_sha256: Some("a".repeat(64)),
            ..ProviderFile::default()
        }),
        ..Seen::default()
    }
}

fn invalid() -> Seen {
    Seen {
        problem: Some("not valid".to_owned()),
        ..Seen::default()
    }
}

#[test]
fn no_file_at_the_start_is_silent() {
    let mut reload = Reload::default();
    for _ in 0..2 {
        let (snapshot, warning) = reload.step(Seen::default());
        assert!(snapshot.is_none() && warning.is_none());
    }
}

#[test]
fn a_change_sends_a_new_snapshot_one_time() {
    let mut reload = Reload::default();
    assert!(reload.step(with_file()).0.is_some());
    assert!(reload.step(with_file()).0.is_none());
}

#[test]
fn a_removed_or_invalid_file_gives_an_empty_snapshot_and_one_warning() {
    for (bad, reason) in [
        (Seen::default as fn() -> Seen, GONE),
        (invalid, "not valid"),
    ] {
        let mut reload = Reload::default();
        reload.step(with_file());
        let (snapshot, warning) = reload.step(bad());
        let shown = format!("{snapshot:?}");
        assert!(shown.contains("beaver: None"), "{shown}");
        assert_eq!(warning.as_deref(), Some(reason));
        for _ in 0..3 {
            let (snapshot, warning) = reload.step(bad());
            assert!(snapshot.is_none() && warning.is_none());
        }
        // A good file works again, and the next problem is logged again.
        assert!(reload.step(with_file()).0.is_some());
        assert_eq!(reload.step(bad()).1.as_deref(), Some(reason));
    }
}

#[test]
fn new_model_lists_send_a_new_snapshot() {
    let mut reload = Reload::default();
    reload.step(with_file());
    let same = Seen {
        models: Some((None, Cache::default())),
        ..with_file()
    };
    assert!(reload.step(same).0.is_none());
    let list = r#"{"providers":{"p":{"base_url":"https://a.example","attempted_ms":1,
        "fetched_ms":1,"error":null,"models":{}}}}"#;
    let new = Seen {
        models: serde_json::from_str(list).ok().map(|cache| (None, cache)),
        ..with_file()
    };
    assert!(reload.step(new).0.is_some());
    assert!(reload.step(with_file()).0.is_none());
}
