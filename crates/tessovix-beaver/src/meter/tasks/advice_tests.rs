//! The effort saver in the breakdown. All data here is invented. Costs: Sonnet 4 input is 3 USD
//! for 1M tokens, so 100,000 input tokens cost 0.30 and 50,000 cost 0.15.

use serde_json::{Value, json};

use super::advice::{SLACK_MS, Saver};
use super::tests::{ROOT, Subject, at, commit, git, ms, prompt, records, request};
use super::{Summary, summarize};
use crate::meter::Effort;
use crate::meter::breakdown::{breakdown, to_json, to_text};
use crate::price::Prices;
use crate::profile::salted_hash;
use crate::saver::{NoAdvice, ShadowEvent};

const SALT: &str = "test-salt";
const NOW: u64 = 1_900_000_000_000;

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

fn with_effort(session: &str, ts: &str, id: &str, input: u64, effort: &str) -> Value {
    let mut line = request(session, ts, id, input, &[]);
    line["effort"] = json!(effort);
    line
}

fn event(session: &str, ts_ms: u64, current: Effort, advised: Option<Effort>) -> ShadowEvent {
    ShadowEvent {
        ts_ms,
        session: salted_hash(SALT, session),
        current: Some(current),
        advised,
        reason: advised.is_none().then_some(NoAdvice::SmallSaving),
        untested: false,
        arm: None,
        shown: false,
    }
}

/// s1: high 0.30 then medium 0.15, so the task is high at 0.45 and follows the advice. s2: high
/// 0.30. s3: high 0.30. One commit at 11:00 ends the three tasks.
fn files() -> Vec<Vec<Value>> {
    let one = vec![
        prompt("s1", &at(10, 0), "a"),
        with_effort("s1", &at(10, 1), "m1", 100_000, "high"),
        prompt("s1", &at(10, 5), "b"),
        with_effort("s1", &at(10, 6), "m2", 50_000, "medium"),
    ];
    let two = vec![
        prompt("s2", &at(10, 0), "c"),
        with_effort("s2", &at(10, 1), "m3", 100_000, "high"),
    ];
    let three = vec![
        prompt("s3", &at(10, 0), "d"),
        with_effort("s3", &at(10, 1), "m4", 100_000, "high"),
    ];
    vec![one, two, three]
}

fn run(events: &[ShadowEvent]) -> Summary {
    let saver = Saver {
        salt: SALT,
        events,
        now_ms: NOW,
        ab_started_ms: None,
    };
    let commits = vec![commit(ms(11, 0), &[], Subject::Feat)];
    summarize(
        &records(&files()),
        &Prices::default(),
        &git(commits),
        Some(&saver),
    )
}

#[test]
fn a_task_gets_the_event_of_its_first_prompt() {
    let events = [
        event("s1", ms(10, 0), Effort::High, Some(Effort::Medium)),
        event("s1", ms(10, 5), Effort::High, None),
        // Two seconds after the prompt line: inside the task.
        event("s3", ms(10, 0) + 2_000, Effort::Xhigh, None),
        // Before the task of s2 by more than the slack: no event for that task.
        event(
            "s2",
            ms(10, 0) - SLACK_MS - 1,
            Effort::High,
            Some(Effort::Medium),
        ),
    ];
    let shadow = run(&events).row.effort_shadow;
    let Some(shadow) = shadow else {
        panic!("no shadow row");
    };
    assert_eq!(shadow.events, 4);
    assert_eq!(shadow.advised.passed, 1);
    assert!(close(shadow.advised.median_cost_usd, 0.45));
    assert!(close(shadow.advised.rework_share, 0.0));
    assert_eq!(shadow.not_advised.passed, 1);
    assert!(close(shadow.not_advised.median_cost_usd, 0.30));
    assert_eq!(shadow.advice_followed, 1);
}

#[test]
fn a_task_at_low_is_in_no_group() {
    let events = [event("s2", ms(10, 0), Effort::Low, None)];
    let shadow = run(&events).row.effort_shadow;
    assert_eq!(shadow.as_ref().map(|s| s.advised.passed), Some(0));
    assert_eq!(shadow.as_ref().map(|s| s.not_advised.passed), Some(0));
    assert_eq!(shadow.and_then(|s| s.not_advised.median_cost_usd), None);
}

#[test]
fn the_numbers_have_all_repositories_and_each_repository() {
    let summary = run(&[]);
    assert!(summary.row.effort_shadow.is_none());
    let Some(stats) = summary.stats else {
        panic!("no numbers");
    };
    assert_eq!(stats.written_ms, NOW);
    assert_eq!(stats.all.len(), 1);
    let high = stats.all[0];
    assert_eq!((high.effort, high.passed), (Effort::High, 3));
    assert!(close(high.median_cost_usd, 0.30));
    assert_eq!(stats.repos.len(), 1);
    assert_eq!(stats.repos[0].repo, salted_hash(SALT, ROOT));
    assert_eq!(stats.repos[0].levels, stats.all);
}

#[test]
fn the_report_shows_the_shadow_rows_or_not_available() {
    let commits = vec![commit(ms(11, 0), &[], Subject::Feat)];
    let records = records(&files());
    let mut result = breakdown(&records, &Prices::default());
    result.set_tasks(summarize(&records, &Prices::default(), &git(commits), None).row);
    let text = to_text(&result);
    assert!(
        text.contains("effort advice (shadow): not available"),
        "{text}"
    );
    let events = [event("s1", ms(10, 0), Effort::High, Some(Effort::Medium))];
    let mut result = breakdown(&records, &Prices::default());
    result.set_tasks(run(&events).row);
    let text = to_text(&result);
    assert!(
        text.contains("Shadow mode: Beaver shows no advice."),
        "{text}"
    );
    assert!(text.contains("advice followed: 1"), "{text}");
    let json: Value =
        serde_json::from_str(&to_json(&result).unwrap_or_default()).unwrap_or_default();
    let shadow = &json["detail"]["tasks"]["effort_shadow"];
    assert_eq!(shadow["advised"]["passed"], 1);
    assert_eq!(shadow["advice_followed"], 1);
    assert_eq!(shadow["shadow_summary"]["total"], 1);
    assert_eq!(shadow["shadow_summary"]["advised"]["medium"], 1);
    assert!(!text.contains(ROOT) && !text.contains(SALT));
}
