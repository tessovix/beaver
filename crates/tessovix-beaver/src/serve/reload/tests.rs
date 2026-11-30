use std::path::PathBuf;
use std::time::Duration;

use super::*;
use crate::settings::LocalSettings;

fn settings(model: Option<&str>) -> Settings {
    Settings {
        local: model.map(|model| LocalSettings {
            url: "http://127.0.0.1:8081".to_owned(),
            model: model.to_owned(),
        }),
        ..Settings::default()
    }
}

fn backend(model: &str) -> Option<LocalBackend> {
    Some(LocalBackend::new("http://127.0.0.1:8081", model).unwrap())
}

fn broken() -> Result<Option<Settings>, SettingsError> {
    Err(SettingsError::Parse { line: 1, column: 1 })
}

#[test]
fn a_changed_value_is_sent_and_an_equal_value_is_not() {
    let mut reload = Reload::new(true);
    let step = reload.step(&None, Ok(Some(settings(Some("a")))));
    assert_eq!(step, Step::Send(backend("a")));
    let step = reload.step(&backend("a"), Ok(Some(settings(Some("a")))));
    assert_eq!(step, Step::Keep);
    let step = reload.step(&backend("a"), Ok(Some(settings(None))));
    assert_eq!(step, Step::Send(None));
}

#[test]
fn an_invalid_file_keeps_the_value_and_warns_one_time() {
    let mut reload = Reload::new(true);
    let current = backend("a");
    assert!(matches!(reload.step(&current, broken()), Step::Warn(_)));
    assert_eq!(reload.step(&current, broken()), Step::Keep);
    assert_eq!(reload.step(&current, Ok(None)), Step::Keep);
    // A good file resets the warning.
    let good = Ok(Some(settings(Some("a"))));
    assert_eq!(reload.step(&current, good), Step::Keep);
    assert!(matches!(reload.step(&current, broken()), Step::Warn(_)));
}

#[test]
fn a_file_that_goes_away_keeps_the_value_and_warns_one_time() {
    let mut reload = Reload::new(true);
    let current = backend("a");
    assert!(matches!(reload.step(&current, Ok(None)), Step::Warn(_)));
    assert_eq!(reload.step(&current, Ok(None)), Step::Keep);
}

#[test]
fn no_file_from_the_start_is_not_a_problem() {
    let mut reload = Reload::new(false);
    assert_eq!(reload.step(&None, Ok(None)), Step::Keep);
    let step = reload.step(&None, Ok(Some(settings(Some("a")))));
    assert_eq!(step, Step::Send(backend("a")));
    assert!(matches!(
        reload.step(&backend("a"), Ok(None)),
        Step::Warn(_)
    ));
}

#[test]
fn a_value_that_is_not_valid_is_not_sent() {
    let mut reload = Reload::new(true);
    let step = reload.step(&backend("a"), Ok(Some(settings(Some(" ")))));
    assert!(matches!(step, Step::Warn(_)));
}

fn temp_file() -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("beaver-reload-{}", uuid::Uuid::new_v4()));
    let file = crate::settings::settings_path(&dir);
    (dir, file)
}

#[tokio::test]
async fn the_watcher_follows_the_file_and_keeps_the_last_good_value() {
    let (dir, file) = temp_file();
    settings(Some("a")).save(&file).unwrap();
    let source = LocalSource::File(file.clone());
    let mut local = watch_local(source, Duration::from_millis(10)).unwrap();
    assert_eq!(*local.borrow(), backend("a"));
    settings(Some("b")).save(&file).unwrap();
    let changed = tokio::time::timeout(Duration::from_secs(5), local.changed()).await;
    changed.unwrap().unwrap();
    assert_eq!(*local.borrow_and_update(), backend("b"));
    std::fs::write(&file, "{ broken").unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(*local.borrow(), backend("b"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_fixed_value_stays_and_an_invalid_file_fails_at_the_start() {
    let fixed = LocalSource::Fixed(backend("a"));
    let local = watch_local(fixed, Duration::from_millis(10)).unwrap();
    assert_eq!(*local.borrow(), backend("a"));
    let (dir, file) = temp_file();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&file, "{ broken").unwrap();
    assert!(watch_local(LocalSource::File(file), RELOAD_EVERY).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
