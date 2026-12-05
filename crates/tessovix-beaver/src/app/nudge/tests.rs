#![allow(clippy::unwrap_used, reason = "test code")]

use super::*;
use crate::settings::settings_path;

fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn the_status_names_the_source() {
    let mut settings = Settings::default();
    assert_eq!(
        describe(&settings, &no_env),
        "The context notice is on: your setting."
    );
    settings.nudge.enabled = false;
    assert_eq!(
        describe(&settings, &no_env),
        "The context notice is off: your setting."
    );
    let on = |name: &str| (name == "BEAVER_NUDGE").then(|| "1".to_owned());
    assert_eq!(
        describe(&settings, &on),
        "The context notice is on: the variable BEAVER_NUDGE says so."
    );
}

#[test]
fn the_switch_is_saved_in_the_settings_file() {
    let dir = std::env::temp_dir().join(format!("beaver-nudge-{}", uuid::Uuid::new_v4()));
    let file = settings_path(&dir);
    let mut settings = Settings::load(&file).unwrap();
    settings.nudge.enabled = false;
    settings.save(&file).unwrap();
    assert!(!Settings::load(&file).unwrap().nudge.enabled);
    settings.nudge.enabled = true;
    settings.save(&file).unwrap();
    assert!(Settings::load(&file).unwrap().nudge.enabled);
    std::fs::remove_dir_all(dir).ok();
}
