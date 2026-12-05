//! Compare numbers. All data here is invented. Prices of "sonnet" per million tokens: input 3,
//! cache read 0.30, cache write 3.75, output 15 USD. The date of the compare is 2026-11-10.

use serde_json::{Value, json};

use super::session::family_of;
use super::{Compare, CompareError, run, stats};
use crate::meter::tests::{TS, assistant, collect, user};
use crate::meter::time::parse_utc_ms;
use crate::price::Prices;

const SONNET: &str = "claude-sonnet-4";
const HAIKU: &str = "claude-haiku-4-5";
const SINCE: &str = "2026-11-10";
const BEFORE_DAY: u32 = 5;
const AFTER_DAY: u32 = 15;
const SECRET_SESSION: &str = "SESSION-SECRET-7f3a";

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn now_ms() -> u64 {
    parse_utc_ms("2026-12-01T00:00:00Z").unwrap()
}

/// One session: a prompt, then one request with `usage`, on `day` at minute `index`.
fn session(name: &str, day: u32, index: u32, model: &str, usage: &Value) -> Vec<Value> {
    let time = |second: u32| {
        json!(format!(
            "2026-11-{day:02}T{:02}:{:02}:{second:02}.000Z",
            index / 60,
            index % 60
        ))
    };
    let mut prompt = user(name, json!("hello"));
    prompt["timestamp"] = time(0);
    let mut request = assistant(name, &format!("{name}-r"), model, usage.clone());
    request["timestamp"] = time(1);
    vec![prompt, request]
}

/// `count` sessions on one side. `usage` gives the usage of the session with this index.
fn side(prefix: &str, day: u32, count: u32, usage: impl Fn(u32) -> Value) -> Vec<Value> {
    (0..count)
        .flat_map(|i| session(&format!("{prefix}{i}"), day, i, SONNET, &usage(i)))
        .collect()
}

fn input(tokens: u64) -> Value {
    json!({"input_tokens": tokens})
}

fn compare(lines: &[Value]) -> Compare {
    run(&collect(lines), &Prices::default(), SINCE, now_ms()).unwrap()
}

fn sides(before: Vec<Value>, after: Vec<Value>) -> Vec<Value> {
    [before, after].concat()
}

#[test]
fn cheaper_after_sessions_give_lower_and_the_exact_medians() {
    let lines = sides(
        side("b", BEFORE_DAY, 22, |_| input(1_000_000)),
        side("a", AFTER_DAY, 21, |_| input(500_000)),
    );
    let result = compare(&lines);
    assert_eq!(result.verdict, "lower");
    assert!(!result.weak);
    assert_eq!(
        (result.before.usable_sessions, result.after.usable_sessions),
        (22, 21)
    );
    let change = result.change.unwrap();
    assert!(close(change.usd_per_prompt.before, 3.0));
    assert!(close(change.usd_per_prompt.after, 1.5));
    assert!(close(change.usd_per_prompt.change, -1.5));
    assert!(close(change.usd_per_prompt.change_percent.unwrap(), -50.0));
    assert!(change.interval_usd[1] < 0.0);
}

#[test]
fn the_median_of_an_even_count_is_the_mean_of_the_middle_values() {
    assert!(close(stats::median(&[4.0, 1.0, 2.0, 3.0]), 2.5));
    assert!(close(stats::median(&[5.0, 1.0, 3.0]), 3.0));
    assert!(close(stats::median(&[]), 0.0));
}

#[test]
fn identical_sides_give_no_clear_change() {
    let usage = |i: u32| input(100_000 * (1 + u64::from(i % 5)));
    let lines = sides(
        side("b", BEFORE_DAY, 25, usage),
        side("a", AFTER_DAY, 25, usage),
    );
    let result = compare(&lines);
    assert_eq!(result.verdict, "no clear change");
    let change = result.change.unwrap();
    assert!(close(change.usd_per_prompt.change, 0.0));
    assert!(change.interval_usd[0] <= 0.0 && change.interval_usd[1] >= 0.0);
}

#[test]
fn a_side_with_five_sessions_gives_not_enough_data() {
    let lines = sides(
        side("b", BEFORE_DAY, 5, |_| input(1_000_000)),
        side("a", AFTER_DAY, 30, |_| input(500_000)),
    );
    let result = compare(&lines);
    assert_eq!(result.verdict, "not enough data");
    assert!(result.weak);
    // The numbers stay.
    assert!(close(result.change.unwrap().usd_per_prompt.change, -1.5));
}

#[test]
fn a_side_with_no_session_has_no_change_numbers() {
    let result = compare(&side("b", BEFORE_DAY, 20, |_| input(1_000_000)));
    assert_eq!(result.verdict, "not enough data");
    assert!(result.change.is_none());
    assert_eq!(result.model, None);
}

#[test]
fn a_session_on_both_sides_is_excluded_and_counted() {
    let mut lines = sides(
        side("b", BEFORE_DAY, 20, |_| input(1_000_000)),
        side("a", AFTER_DAY, 20, |_| input(500_000)),
    );
    lines.extend(session("x", BEFORE_DAY, 0, SONNET, &input(9_000_000)));
    let mut late = session("x", AFTER_DAY, 0, SONNET, &input(9_000_000));
    late[1]["message"]["id"] = json!("x-late");
    late[1]["requestId"] = json!("req-x-late");
    lines.extend(late);
    let result = compare(&lines);
    assert_eq!(result.straddling_sessions, 1);
    assert_eq!(
        (result.before.usable_sessions, result.after.usable_sessions),
        (20, 20)
    );
    assert!(close(result.change.unwrap().usd_per_prompt.before, 3.0));
}

#[test]
fn sessions_of_the_other_model_are_removed_and_counted() {
    let mut lines = sides(
        side("b", BEFORE_DAY, 20, |_| input(1_000_000)),
        side("a", AFTER_DAY, 20, |_| input(500_000)),
    );
    for i in 0..2 {
        lines.extend(session(
            &format!("hb{i}"),
            BEFORE_DAY,
            40 + i,
            HAIKU,
            &input(1),
        ));
    }
    for i in 0..3 {
        lines.extend(session(
            &format!("ha{i}"),
            AFTER_DAY,
            40 + i,
            HAIKU,
            &input(1),
        ));
    }
    let result = compare(&lines);
    assert_eq!(result.model.as_deref(), Some(SONNET));
    assert_eq!(result.before.excluded_other_model, 2);
    assert_eq!(result.after.excluded_other_model, 3);
    assert_eq!(
        (result.before.usable_sessions, result.after.usable_sessions),
        (20, 20)
    );
    // The share is of all sessions of the side, before the filter.
    let haiku = result
        .after
        .model_share
        .iter()
        .find(|s| s.family == "haiku")
        .unwrap();
    assert!(close(haiku.share, 3.0 / 23.0));
}

#[test]
fn a_session_with_no_prompt_or_no_price_is_skipped_and_counted() {
    let mut lines = side("b", BEFORE_DAY, 20, |_| input(1_000_000));
    lines.extend(side("a", AFTER_DAY, 20, |_| input(500_000)));
    // No prompt: only a request.
    lines.push(assistant("np", "np-r", SONNET, input(1)));
    lines.last_mut().unwrap()["timestamp"] = json!("2026-11-15T09:00:00.000Z");
    // One request with no price, in a session of the kept model.
    let mut unpriced = session("up", AFTER_DAY, 50, SONNET, &input(1));
    for n in 0..3 {
        unpriced.extend(session("up", AFTER_DAY, 50, SONNET, &input(1)).split_off(1));
        let line = unpriced.last_mut().unwrap();
        line["message"]["id"] = json!(format!("up-{n}"));
        line["requestId"] = json!(format!("req-up-{n}"));
    }
    let mut odd = assistant("up", "up-odd", "mystery-model-1", input(1));
    odd["timestamp"] = json!("2026-11-15T00:50:30.000Z");
    unpriced.push(odd);
    lines.extend(unpriced);
    let result = compare(&lines);
    assert_eq!(result.after.excluded_no_prompt, 1);
    assert_eq!(result.after.excluded_unpriced, 1);
    assert_eq!(result.after.usable_sessions, 20);
}

#[test]
fn tokens_can_fall_while_usd_rises() {
    // Before: 1M cache read tokens, $0.30. After: 200K cache write tokens, $0.75.
    let lines = sides(
        side(
            "b",
            BEFORE_DAY,
            20,
            |_| json!({"cache_read_input_tokens": 1_000_000}),
        ),
        side(
            "a",
            AFTER_DAY,
            20,
            |_| json!({"cache_creation_input_tokens": 200_000}),
        ),
    );
    let result = compare(&lines);
    let change = result.change.as_ref().unwrap();
    assert!(close(
        change.tokens_per_prompt.change_percent.unwrap(),
        -80.0
    ));
    assert!(close(change.usd_per_prompt.change_percent.unwrap(), 150.0));
    assert!(close(change.cache_write_usd_per_prompt.after, 0.75));
    assert!(close(change.cache_read_usd_per_prompt.before, 0.3));
    assert_eq!(result.verdict, "higher");
    let text = super::to_text(&result);
    assert!(text.contains("(-80.0%)"), "{text}");
    assert!(text.contains("(+150.0%)"), "{text}");
}

#[test]
fn the_same_data_gives_the_same_output_in_each_run() {
    let usage = |i: u32| input(100_000 * (1 + u64::from(i * 7 % 11)));
    let lines = sides(
        side("b", BEFORE_DAY, 30, usage),
        side("a", AFTER_DAY, 30, |i| usage(i + 3)),
    );
    let first = compare(&lines);
    let second = compare(&lines);
    assert_eq!(super::to_text(&first), super::to_text(&second));
    assert_eq!(
        super::to_json(&first).unwrap(),
        super::to_json(&second).unwrap()
    );
}

#[test]
fn a_bad_date_gives_an_error() {
    let lines = side("b", BEFORE_DAY, 3, |_| input(1));
    let records = collect(&lines);
    let check = |since: &str| run(&records, &Prices::default(), since, now_ms()).map(|_| ());
    for bad in [
        "",
        "2026-13-01",
        "2026-02-30",
        "2026-11-5",
        "26-11-10",
        "2026/11/10",
        "2026-11-10T00:00",
        " 2026-11-10",
        "+026-11-10",
        "2026-11-1é",
    ] {
        assert_eq!(check(bad), Err(CompareError::BadDate), "{bad:?}");
    }
    assert_eq!(check("2099-01-01"), Err(CompareError::Future));
    assert_eq!(
        check("2026-11-04"),
        Err(CompareError::BeforeFirstLog("2026-11-05".to_owned()))
    );
    assert_eq!(check("2026-11-05"), Ok(()));
    let none = collect(&[]);
    let error = run(&none, &Prices::default(), SINCE, now_ms()).map(|_| ());
    assert_eq!(error, Err(CompareError::NoLogs));
}

#[test]
fn no_session_id_and_no_path_reach_the_output() {
    let mut lines = sides(
        side("b", BEFORE_DAY, 16, |_| input(1_000_000)),
        side("a", AFTER_DAY, 16, |_| input(500_000)),
    );
    lines.extend(session(SECRET_SESSION, AFTER_DAY, 55, SONNET, &input(1)));
    let result = compare(&lines);
    for text in [super::to_text(&result), super::to_json(&result).unwrap()] {
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains("/work"), "{text}");
        assert!(!text.contains(TS), "{text}");
    }
}

#[test]
fn the_text_has_the_confounders_and_the_note() {
    let lines = sides(
        side("b", BEFORE_DAY, 16, |_| input(1_000_000)),
        side("a", AFTER_DAY, 16, |_| input(500_000)),
    );
    let text = super::to_text(&compare(&lines));
    for part in [
        "verdict: lower",
        "confounders:",
        "sonnet 100.0%",
        "median requests 1.0",
        "median startup tokens 500000",
        "excluded: other model 0, no prompt 0, no price 0",
        "Beaver shows a difference, not a cause",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
}

#[test]
fn the_bootstrap_is_fixed_and_holds_the_change() {
    let before: Vec<f64> = (0..20).map(|i| 10.0 + f64::from(i)).collect();
    let after: Vec<f64> = (0..20).map(|i| 5.0 + f64::from(i)).collect();
    let (low, high) = stats::bootstrap_interval(&before, &after);
    assert_eq!((low, high), stats::bootstrap_interval(&before, &after));
    assert!(low <= -5.0 && -5.0 <= high, "{low} {high}");
    assert_eq!(stats::bootstrap_interval(&[], &after), (0.0, 0.0));
}

#[test]
fn a_model_name_gives_a_family() {
    assert_eq!(family_of("claude-Sonnet-4"), "sonnet");
    assert_eq!(family_of("gpt-5"), "gpt");
    assert_eq!(family_of("acme-secret-model"), "other");
}
