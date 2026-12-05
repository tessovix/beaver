#![allow(clippy::unwrap_used, reason = "test code")]

use super::*;
use crate::settings::settings_path;

fn no_env(_: &str) -> Option<String> {
    None
}

fn temp_file() -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("beaver-notice-{}", uuid::Uuid::new_v4()));
    (settings_path(&dir), dir)
}

#[test]
fn the_notice_is_saved_and_shown_once() {
    let (file, dir) = temp_file();
    let mut first = Vec::new();
    announce_to(&file, &no_env, &mut first);
    assert!(
        String::from_utf8(first)
            .unwrap()
            .contains("beaver telemetry off")
    );
    assert!(Settings::load(&file).unwrap().telemetry.notice_shown);
    let mut second = Vec::new();
    announce_to(&file, &no_env, &mut second);
    assert!(second.is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_file_that_is_not_valid_gives_no_notice_and_stays() {
    let (file, dir) = temp_file();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&file, r#"{"port": 1}"#).unwrap();
    let mut out = Vec::new();
    announce_to(&file, &no_env, &mut out);
    assert!(out.is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"port": 1}"#);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_text_after_a_change_names_the_state() {
    let mut settings = Settings::default();
    settings.telemetry.enabled = false;
    assert_eq!(status_after_set(&settings, false), "The setting is off.");
}
