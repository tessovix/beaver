#![allow(clippy::unwrap_used, reason = "test code")]

use super::*;
use crate::settings::settings_path;

fn temp_file() -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("beaver-ask-{}", uuid::Uuid::new_v4()));
    (settings_path(&dir), dir)
}

#[test]
fn the_answer_is_saved_and_asked_once() {
    let (file, dir) = temp_file();
    let mut out = Vec::new();
    ask_to(&file, true, &mut "yes\n".as_bytes(), &mut out);
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("beaver telemetry show")
    );
    assert_eq!(Settings::load(&file).unwrap().telemetry.answer, Answer::Yes);
    let mut second = Vec::new();
    ask_to(&file, true, &mut "n\n".as_bytes(), &mut second);
    assert!(second.is_empty());
    assert_eq!(Settings::load(&file).unwrap().telemetry.answer, Answer::Yes);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn no_terminal_writes_no_file() {
    let (file, dir) = temp_file();
    let mut out = Vec::new();
    ask_to(&file, false, &mut "y\n".as_bytes(), &mut out);
    assert!(out.is_empty());
    assert!(!file.exists());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_file_that_is_not_valid_gives_no_question_and_stays() {
    let (file, dir) = temp_file();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&file, r#"{"port": 1}"#).unwrap();
    let mut out = Vec::new();
    ask_to(&file, true, &mut "y\n".as_bytes(), &mut out);
    assert!(out.is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"port": 1}"#);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_status_names_the_three_states() {
    let mut settings = Settings::default();
    assert!(
        describe(&settings).starts_with("The usage report: not asked yet (you did not answer yet)")
    );
    settings.telemetry.answer_now(Answer::No);
    assert_eq!(
        describe(&settings),
        "The usage report is off: your answer is no."
    );
    settings.telemetry.question_version = 0;
    assert!(describe(&settings).contains("not asked yet (the question changed"));
}

#[test]
fn no_server_means_no_task() {
    assert!(spawn_report_to(None, Duration::ZERO).is_none());
    assert!(spawn_report().is_none());
}
