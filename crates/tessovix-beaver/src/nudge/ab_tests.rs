#![allow(clippy::unwrap_used, reason = "test code")]
//! The A/B test of the effort advice in the hook, with made-up files in a temporary directory.

use serde_json::{Value, json};

use super::shadow_tests::{Fixture, NOW_MS, advising, level};
use super::store::{load_states, state_path};
use super::*;
use crate::meter::Effort;
use crate::paths::load_or_create_salt;
use crate::profile::salted_hash;
use crate::saver::{Arm, EffortMode, EffortStats, arm_of, save_stats, stats_path};
use crate::settings::settings_path;

const TESTED_LINE: &str =
    "Beaver: tasks here cost about 3.0x more at high than at medium. Try /effort medium.";

fn write_stats(fx: &Fixture, levels: Vec<crate::saver::LevelStats>) {
    let stats = EffortStats {
        written_ms: NOW_MS,
        all: levels,
        repos: Vec::new(),
    };
    save_stats(&stats_path(&fx.data), &stats).unwrap();
}

/// A host with the mode `ab`. `notice`: the context notice is on.
fn host(fx: &Fixture, notice: bool) -> Host<'static> {
    let file = settings_path(&fx.base.join("config"));
    let mut settings = crate::settings::Settings::default();
    settings.saver.effort = EffortMode::Ab;
    settings.nudge.enabled = notice;
    settings.save(&file).unwrap();
    let mut host = fx.host();
    host.settings_file = Some(file);
    host
}

/// The input of a session that is in `arm`. The salt of the data directory decides the arm.
fn stdin_in(fx: &Fixture, arm: Arm) -> (String, String) {
    let salt = load_or_create_salt(&fx.data).unwrap();
    let id = (0..)
        .map(|n| format!("session-{n}"))
        .find(|id| arm_of(&salted_hash(&salt, id)) == arm)
        .unwrap();
    let text = fx.stdin("/w").replace(super::shadow_tests::SESSION, &id);
    (text, salted_hash(&salt, &id))
}

fn message(out: &str) -> String {
    let value: Value = serde_json::from_str(out).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 1);
    value["systemMessage"].as_str().unwrap().to_owned()
}

#[test]
fn the_show_arm_gets_the_tested_line_once_for_each_session() {
    let fx = Fixture::new(1_000, json!("high"));
    write_stats(&fx, advising());
    let host = host(&fx, false);
    let (stdin, hash) = stdin_in(&fx, Arm::Show);
    let out = run(stdin.as_bytes(), &host).unwrap();
    assert_eq!(message(&out), TESTED_LINE);
    assert_eq!(run(stdin.as_bytes(), &host), None);
    let events = fx.shadow();
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].arm, events[0].shown), (Some(Arm::Show), true));
    assert_eq!((events[1].arm, events[1].shown), (Some(Arm::Show), false));
    assert_eq!(events[1].advised, Some(Effort::Medium));
    assert!(load_states(&state_path(&fx.data))[&hash].effort_shown);
}

#[test]
fn another_session_of_the_show_arm_gets_its_own_line() {
    let fx = Fixture::new(1_000, json!("high"));
    write_stats(&fx, advising());
    let host = host(&fx, false);
    let (first, _) = stdin_in(&fx, Arm::Show);
    assert!(run(first.as_bytes(), &host).is_some());
    let salt = load_or_create_salt(&fx.data).unwrap();
    let other = (1000..)
        .map(|n| format!("other-{n}"))
        .find(|id| arm_of(&salted_hash(&salt, id)) == Arm::Show)
        .unwrap();
    let second = fx.stdin("/w").replace(super::shadow_tests::SESSION, &other);
    assert!(run(second.as_bytes(), &host).is_some());
}

#[test]
fn the_control_arm_never_gets_a_line_and_keeps_its_record() {
    let fx = Fixture::new(1_000, json!("high"));
    write_stats(&fx, advising());
    let host = host(&fx, false);
    let (stdin, _) = stdin_in(&fx, Arm::Control);
    assert_eq!(run(stdin.as_bytes(), &host), None);
    assert_eq!(run(stdin.as_bytes(), &host), None);
    let events = fx.shadow();
    assert_eq!(events.len(), 2);
    for event in events {
        assert_eq!((event.arm, event.shown), (Some(Arm::Control), false));
        assert_eq!(event.advised, Some(Effort::Medium));
    }
}

#[test]
fn an_untested_advice_shows_the_untested_line() {
    let fx = Fixture::new(1_000, json!("high"));
    write_stats(&fx, vec![level(Effort::High, 10, 3.0)]);
    let (stdin, _) = stdin_in(&fx, Arm::Show);
    let out = run(stdin.as_bytes(), &host(&fx, false)).unwrap();
    assert_eq!(
        message(&out),
        "Beaver: no numbers for medium effort here yet. Try /effort medium to measure it."
    );
}

#[test]
fn no_advice_shows_no_line_and_keeps_the_flag_down() {
    let fx = Fixture::new(1_000, json!("high"));
    let (stdin, hash) = stdin_in(&fx, Arm::Show);
    assert_eq!(run(stdin.as_bytes(), &host(&fx, false)), None);
    assert_eq!(fx.shadow()[0].arm, Some(Arm::Show));
    assert!(!fx.shadow()[0].shown);
    assert!(
        !load_states(&state_path(&fx.data))
            .get(&hash)
            .is_some_and(|s| s.effort_shown)
    );
}

#[test]
fn a_notice_and_the_line_share_one_object_with_two_lines() {
    let fx = Fixture::new(180_000, json!("high"));
    write_stats(&fx, advising());
    let (stdin, _) = stdin_in(&fx, Arm::Show);
    let out = run(stdin.as_bytes(), &host(&fx, true)).unwrap();
    let text = message(&out);
    let (notice, line) = text.split_once('\n').unwrap();
    assert!(notice.contains("180k"), "{notice}");
    assert_eq!(line, TESTED_LINE);
    assert!(fx.shadow()[0].shown);
}

#[test]
fn the_control_arm_gets_only_the_notice() {
    let fx = Fixture::new(180_000, json!("high"));
    write_stats(&fx, advising());
    let (stdin, _) = stdin_in(&fx, Arm::Control);
    let text = message(&run(stdin.as_bytes(), &host(&fx, true)).unwrap());
    assert!(text.contains("180k") && !text.contains('\n'), "{text}");
}

#[test]
fn the_mode_shadow_never_shows_the_line_and_has_no_arm() {
    let fx = Fixture::new(1_000, json!("high"));
    write_stats(&fx, advising());
    let (stdin, _) = stdin_in(&fx, Arm::Show);
    assert_eq!(run(stdin.as_bytes(), &fx.host()), None);
    let event = &fx.shadow()[0];
    assert_eq!((event.arm, event.shown), (None, false));
}
