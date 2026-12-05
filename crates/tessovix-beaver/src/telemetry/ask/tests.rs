#![allow(clippy::unwrap_used, reason = "test code")]

use super::*;
use crate::telemetry::{QUESTION_VERSION, TelemetrySettings};

/// Runs the question with `typed` as input. Returns the settings, the output, and the result.
fn run(mut settings: Settings, is_terminal: bool, typed: &str) -> (Settings, String, bool) {
    let mut out = Vec::new();
    let changed = ask_if_due(&mut settings, is_terminal, &mut typed.as_bytes(), &mut out).unwrap();
    (settings, String::from_utf8(out).unwrap(), changed)
}

#[test]
fn y_and_yes_in_any_case_mean_yes() {
    for typed in ["y\n", "yes\n", "Y\n", "YES\n", " y \n"] {
        let (settings, out, changed) = run(Settings::default(), true, typed);
        assert_eq!(settings.telemetry.answer, Answer::Yes, "{typed:?}");
        assert_eq!(settings.telemetry.question_version, QUESTION_VERSION);
        assert!(changed);
        assert!(out.contains("beaver telemetry show"));
        assert!(out.ends_with("[y/N] "));
    }
}

#[test]
fn enter_n_and_garbage_mean_no() {
    for typed in ["\n", "n\n", "no\n", "maybe\n", "yess\n", "ye\n"] {
        let (settings, _, changed) = run(Settings::default(), true, typed);
        assert_eq!(settings.telemetry.answer, Answer::No, "{typed:?}");
        assert_eq!(settings.telemetry.question_version, QUESTION_VERSION);
        assert!(changed);
    }
}

#[test]
fn the_end_of_input_keeps_the_answer_unset() {
    let (settings, _, changed) = run(Settings::default(), true, "");
    assert_eq!(settings.telemetry, TelemetrySettings::default());
    assert!(!changed);
}

#[test]
fn no_terminal_prints_nothing_and_keeps_the_answer() {
    let (settings, out, changed) = run(Settings::default(), false, "y\n");
    assert_eq!(settings.telemetry, TelemetrySettings::default());
    assert!(out.is_empty());
    assert!(!changed);
}

#[test]
fn an_answer_to_the_current_question_is_not_asked_again() {
    for answer in [Answer::Yes, Answer::No] {
        let mut settings = Settings::default();
        settings.telemetry.answer_now(answer);
        let (after, out, changed) = run(settings.clone(), true, "y\n");
        assert_eq!(after, settings);
        assert!(out.is_empty() && !changed);
    }
}

#[test]
fn a_new_question_version_asks_again_also_after_no() {
    for answer in [Answer::Yes, Answer::No] {
        let mut settings = Settings::default();
        settings.telemetry.answer_now(answer);
        settings.telemetry.question_version = QUESTION_VERSION - 1;
        let (after, out, changed) = run(settings, true, "\n");
        assert!(!out.is_empty() && changed);
        assert_eq!(after.telemetry.answer, Answer::No);
        assert_eq!(after.telemetry.question_version, QUESTION_VERSION);
    }
}
