//! Task numbers by reasoning effort. All data here is invented. Costs: Sonnet 4 input is 3 USD
//! and output 15 USD for 1M tokens.

use serde_json::{Value, json};

use super::Task;
use super::effort::{Effort, LEVELS, by_effort, level_of};
use super::tests::{Subject, at, commit, ms, prompt, request, tasks};
use crate::meter::parse::{Body, parse_line};

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

/// A request line with an `effort` field and `output` output tokens.
fn with_effort(session: &str, ts: &str, id: &str, input: u64, output: u64, effort: Value) -> Value {
    let mut line = request(session, ts, id, input, &[]);
    line["message"]["usage"]["output_tokens"] = json!(output);
    if !effort.is_null() {
        line["effort"] = effort;
    }
    line
}

fn parsed_effort(effort: Value) -> Option<Effort> {
    let line = with_effort("s1", &at(10, 0), "m1", 1, 1, effort).to_string();
    match parse_line(line.as_bytes(), false) {
        Ok(Some(entry)) => match entry.body {
            Body::Assistant { request, .. } => request.and_then(|(_, data)| data.effort),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn each_level_parses_and_other_values_do_not() {
    let levels = [
        ("low", Effort::Low),
        ("medium", Effort::Medium),
        ("high", Effort::High),
        ("xhigh", Effort::Xhigh),
        ("max", Effort::Max),
    ];
    for (name, effort) in levels {
        assert_eq!(parsed_effort(json!(name)), Some(effort));
    }
    assert_eq!(parsed_effort(json!("turbo")), None);
    assert_eq!(parsed_effort(json!("High")), None);
    assert_eq!(parsed_effort(json!(3)), None);
    assert_eq!(parsed_effort(Value::Null), None);
}

fn task(efforts: [Option<f64>; LEVELS]) -> Task {
    Task {
        requests: 1,
        efforts,
        ..Task::default()
    }
}

#[test]
fn the_task_effort_is_the_level_with_the_largest_cost() {
    let low_wins = task([Some(0.5), Some(0.3), None, None, None]);
    assert_eq!(level_of(&low_wins), Some(Effort::Low));
    let tie = task([None, Some(0.3), Some(0.3), None, None]);
    assert_eq!(level_of(&tie), Some(Effort::High));
    assert_eq!(level_of(&task([None; LEVELS])), None);
}

#[test]
fn rows_for_two_levels_and_unknown() {
    // s1: medium 100k in + 2k out = 0.30 + 0.03, high 50k in = 0.15. Medium wins: 0.48. An
    // interrupt is a signal. s4: medium 50k in = 0.15. s2: no effort, 0.30. All end at 11:00.
    let one = vec![
        prompt("s1", &at(10, 0), "a"),
        with_effort("s1", &at(10, 1), "m1", 100_000, 2_000, json!("medium")),
        with_effort("s1", &at(10, 2), "m2", 50_000, 0, json!("high")),
        prompt("s1", &at(10, 3), "[Request interrupted by user]"),
    ];
    let two = vec![
        prompt("s2", &at(10, 0), "b"),
        with_effort("s2", &at(10, 1), "m3", 100_000, 0, Value::Null),
    ];
    let four = vec![
        prompt("s4", &at(10, 0), "d"),
        with_effort("s4", &at(10, 1), "m4", 50_000, 0, json!("medium")),
    ];
    // s3: high 50k in = 0.15 after the commit, with no later commit.
    let three = vec![
        prompt("s3", &at(12, 0), "c"),
        with_effort("s3", &at(12, 1), "m5", 50_000, 0, json!("high")),
    ];
    let row = tasks(
        &[one, two, three, four],
        vec![commit(ms(11, 0), &[], Subject::Feat)],
    );
    let names: Vec<&str> = row.by_effort.iter().map(|r| r.effort).collect();
    assert_eq!(names, ["medium", "high", "unknown"]);
    let medium = &row.by_effort[0];
    assert_eq!((medium.passed, medium.no_commit), (2, 0));
    assert!(close(medium.median_passed_cost_usd, 0.315));
    assert!(close(medium.mean_passed_cost_usd, 0.315));
    assert!(close(medium.passed_with_signal_share, 0.5));
    assert_eq!(medium.mean_output_tokens, Some(1_000));
    let high = &row.by_effort[1];
    assert_eq!((high.passed, high.no_commit), (0, 1));
    assert_eq!(high.median_passed_cost_usd, None);
    assert_eq!(high.passed_with_signal_share, None);
    let unknown = &row.by_effort[2];
    assert_eq!((unknown.passed, unknown.no_commit), (1, 0));
    assert!(close(unknown.mean_passed_cost_usd, 0.30));
    assert!(close(unknown.passed_with_signal_share, 0.0));
    assert_eq!(unknown.mean_output_tokens, Some(0));
}

#[test]
fn the_json_lists_low_to_max_then_unknown() {
    let mut list = Vec::new();
    for index in (0..LEVELS).rev() {
        let mut efforts = [None; LEVELS];
        efforts[index] = Some(1.0);
        list.push(task(efforts));
    }
    list.push(task([None; LEVELS]));
    let passed: Vec<(&Task, bool)> = list.iter().map(|task| (task, false)).collect();
    let json = serde_json::to_value(by_effort(&passed, &[], true)).unwrap_or_default();
    let names: Vec<&str> = json
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["effort"].as_str())
        .collect();
    assert_eq!(names, ["low", "medium", "high", "xhigh", "max", "unknown"]);
}
