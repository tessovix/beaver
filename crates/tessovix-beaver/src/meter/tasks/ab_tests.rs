#![allow(clippy::unwrap_used, reason = "test code")]
//! The A/B test of the effort advice joined with the tasks. All data here is invented. Costs:
//! Sonnet 4 input is 3 USD for 1M tokens, so 100,000 input tokens cost 0.30 and 50,000 cost 0.15.

use serde_json::{Value, json};

use super::advice::Saver;
use super::split::walk;
use super::tests::{ROOT, Subject, at, commit, git, ms, prompt, records, request};
use super::{Commit, Event, Kind, Sums, summarize};
use crate::meter::Effort;
use crate::meter::breakdown::{breakdown, to_json, to_text};
use crate::price::Prices;
use crate::profile::salted_hash;
use crate::saver::{AbResult, Arm, ShadowEvent};

const SALT: &str = "test-salt";
const DAY_MS: u64 = 86_400_000;

fn with_effort(session: &str, ts: &str, id: &str, input: u64, effort: &str) -> Value {
    let mut line = request(session, ts, id, input, &[]);
    line["effort"] = json!(effort);
    line
}

fn event(session: &str, current: Effort, arm: Arm) -> ShadowEvent {
    ShadowEvent::new(
        ms(10, 0),
        salted_hash(SALT, session),
        Some(current),
        &Ok(crate::saver::Advice {
            from: current,
            to: Effort::Medium,
            cost_ratio: None,
        }),
    )
    .with_arm(arm, false)
}

/// s1: high 0.30 and medium 0.15. s2, s3, s4: high 0.30. s5 and s6: low 0.30. All end at the
/// commit of 11:00. s7: high 0.30 at 12:00, with no commit.
fn files() -> Vec<Vec<Value>> {
    let one = vec![
        prompt("s1", &at(10, 0), "a"),
        with_effort("s1", &at(10, 1), "m1", 100_000, "high"),
        with_effort("s1", &at(10, 2), "m2", 50_000, "medium"),
    ];
    let mut files = vec![one];
    for session in ["s2", "s3", "s4"] {
        files.push(vec![
            prompt(session, &at(10, 0), "a"),
            with_effort(session, &at(10, 1), &format!("m{session}"), 100_000, "high"),
        ]);
    }
    for session in ["s5", "s6"] {
        files.push(vec![
            prompt(session, &at(10, 0), "a"),
            with_effort(session, &at(10, 1), &format!("m{session}"), 100_000, "low"),
        ]);
    }
    files.push(vec![
        prompt("s7", &at(12, 0), "a"),
        with_effort("s7", &at(12, 1), "m7", 100_000, "high"),
    ]);
    files
}

fn events() -> Vec<ShadowEvent> {
    let mut events = vec![
        event("s1", Effort::High, Arm::Show),
        event("s2", Effort::High, Arm::Show),
        event("s3", Effort::High, Arm::Control),
        event("s4", Effort::High, Arm::Control),
        event("s5", Effort::Low, Arm::Show),
        event("s6", Effort::Low, Arm::Control),
        event("s7", Effort::High, Arm::Show),
    ];
    events[6].ts_ms = ms(12, 0);
    events
}

fn run(events: &[ShadowEvent], started_ms: Option<u64>, now_ms: u64) -> super::Summary {
    let saver = Saver {
        salt: SALT,
        events,
        now_ms,
        ab_started_ms: started_ms,
    };
    let commits = vec![commit(ms(11, 0), &[], Subject::Feat)];
    summarize(
        &records(&files()),
        &Prices::default(),
        &git(commits),
        Some(&saver),
    )
}

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

#[test]
fn each_task_goes_to_the_arm_of_its_event() {
    let summary = run(&events(), Some(ms(10, 0)), ms(10, 0) + DAY_MS);
    let ab = summary.row.effort_ab.unwrap();
    assert_eq!(ab.show.sessions, 4);
    assert_eq!(ab.control.sessions, 3);
    assert_eq!((ab.show.passed, ab.control.passed), (2, 2));
    assert!(close(ab.show.median_cost_usd, 0.375));
    assert!(close(ab.control.median_cost_usd, 0.30));
    assert_eq!((ab.show.followed, ab.control.followed), (1, 0));
    assert_eq!((ab.show.no_commit, ab.control.no_commit), (1, 0));
    assert_eq!(ab.show.rework_share, Some(0.0));
    assert_eq!(ab.result, AbResult::Running);
    assert_eq!(ab.started_ms, Some(ms(10, 0)));
}

#[test]
fn the_result_is_final_after_14_days_and_no_arm_event_gives_no_row() {
    let summary = run(&events(), Some(ms(10, 0)), ms(10, 0) + 14 * DAY_MS);
    // The show median is 0.375 and the control median is 0.30: not cheaper.
    assert_eq!(summary.row.effort_ab.unwrap().result, AbResult::NoSaving);
    let mut plain = events();
    for event in &mut plain {
        event.arm = None;
    }
    assert!(run(&plain, None, 0).row.effort_ab.is_none());
}

#[test]
fn a_failure_loop_counts_in_the_task_and_in_its_signals() {
    let at_ms = |ts_ms, kind| Event { ts_ms, kind };
    let list = [
        at_ms(1, Kind::Prompt),
        at_ms(
            2,
            Kind::Request {
                cost: Some(0.1),
                effort: None,
                output: 1,
            },
        ),
        at_ms(3, Kind::FailureLoop),
        at_ms(4, Kind::FailureLoop),
        at_ms(5, Kind::ReEdit),
    ];
    let commits = [Commit {
        ts_ms: 10,
        files: Vec::new(),
        is_revert: false,
        is_fix: false,
    }];
    let mut sums = Sums::default();
    walk(&list, &commits, &[false], &mut sums);
    let task = &sums.passed[0].0;
    assert_eq!((task.failure_loops, task.signals), (2, 3));
}

#[test]
fn the_report_shows_the_arms_in_text_and_json() {
    let events = events();
    let records = records(&files());
    let mut result = breakdown(&records, &Prices::default());
    result.set_tasks(run(&events, Some(ms(10, 0)), ms(10, 0) + DAY_MS).row);
    let text = to_text(&result);
    assert!(text.contains("effort advice A/B test: running"), "{text}");
    assert!(text.contains("show") && text.contains("control"), "{text}");
    assert!(!text.contains(ROOT) && !text.contains(SALT));
    let json: Value =
        serde_json::from_str(&to_json(&result).unwrap_or_default()).unwrap_or_default();
    let ab = &json["detail"]["tasks"]["effort_ab"];
    assert_eq!(ab["show"]["passed"], 2);
    assert_eq!(ab["control"]["sessions"], 3);
    assert_eq!(ab["result"], "running");
    assert_eq!(
        (ab["min_passed"].clone(), ab["max_days"].clone()),
        (json!(30), json!(14))
    );
    assert!(text.contains("the show arm sees one advice line for each session"));
    assert!(!text.contains("Shadow mode: Beaver shows no advice."));
    result.set_tasks(run(&[], None, 0).row);
    assert!(!to_text(&result).contains("effort advice A/B test"));
}
