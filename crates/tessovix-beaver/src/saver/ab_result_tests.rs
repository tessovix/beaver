#![allow(clippy::unwrap_used, reason = "test code")]
//! The result of the A/B test at the edges of each rule. All data is invented.

use super::*;

const DAY_MS: u64 = 86_400_000;
const START: u64 = 1_800_000_000_000;

fn arm(passed: u64, median: f64, rework: f64) -> ArmNumbers {
    ArmNumbers {
        passed,
        median_cost_usd: Some(median),
        rework_share: Some(rework),
        ..ArmNumbers::default()
    }
}

fn result(show: &ArmNumbers, control: &ArmNumbers, days: u64) -> AbResult {
    ab_result(show, control, Some(START), START + days * DAY_MS)
}

#[test]
fn the_test_runs_until_each_arm_has_30_passed_tasks_or_14_days_pass() {
    let full = arm(30, 0.5, 0.1);
    let control = arm(30, 1.0, 0.1);
    assert_eq!(result(&full, &control, 1), AbResult::Cheaper);
    assert_eq!(result(&arm(29, 0.5, 0.1), &control, 1), AbResult::Running);
    assert_eq!(result(&full, &arm(29, 1.0, 0.1), 1), AbResult::Running);
    let few = arm(29, 0.5, 0.1);
    let day = |days| ab_result(&few, &control, Some(START), START + days * DAY_MS - 1);
    assert_eq!(day(14), AbResult::Running);
    assert_eq!(result(&few, &control, 14), AbResult::Cheaper);
    assert_eq!(ab_result(&few, &control, None, START), AbResult::Running);
}

#[test]
fn the_cost_edge_is_85_percent_of_the_control_median() {
    let control = arm(30, 1.0, 0.1);
    assert_eq!(result(&arm(30, 0.85, 0.1), &control, 1), AbResult::Cheaper);
    assert_eq!(
        result(&arm(30, 0.851, 0.1), &control, 1),
        AbResult::NoSaving
    );
    assert_eq!(result(&arm(30, 1.2, 0.1), &control, 1), AbResult::NoSaving);
}

#[test]
fn the_rework_edge_is_10_points_above_the_control_share() {
    let control = arm(30, 1.0, 0.2);
    assert_eq!(result(&arm(30, 0.5, 0.3), &control, 1), AbResult::Cheaper);
    assert_eq!(
        result(&arm(30, 0.5, 0.301), &control, 1),
        AbResult::NoSaving
    );
}

#[test]
fn an_old_test_with_a_missing_number_is_no_saving() {
    let control = arm(30, 1.0, 0.1);
    let empty = ArmNumbers::default();
    assert_eq!(result(&empty, &control, 14), AbResult::NoSaving);
    assert_eq!(result(&control, &empty, 14), AbResult::NoSaving);
    let no_price = ArmNumbers {
        median_cost_usd: None,
        ..arm(30, 0.5, 0.1)
    };
    assert_eq!(result(&no_price, &control, 1), AbResult::NoSaving);
    assert_eq!(result(&control, &arm(30, 0.0, 0.1), 1), AbResult::NoSaving);
}

#[test]
fn the_changes_are_relative_cost_and_share_points() {
    let (show, control) = (arm(1, 0.5, 0.3), arm(1, 2.0, 0.1));
    assert!((cost_change(&show, &control).unwrap() + 0.75).abs() < 1e-9);
    assert!((rework_change(&show, &control).unwrap() - 0.2).abs() < 1e-9);
    assert_eq!(cost_change(&ArmNumbers::default(), &control), None);
    assert_eq!(rework_change(&show, &ArmNumbers::default()), None);
}

#[test]
fn the_plan_text_has_the_numbers_of_the_stop_rule() {
    assert!(PLAN_TEXT.contains(&AB_MIN_PASSED.to_string()));
    assert!(PLAN_TEXT.contains(&AB_MAX_DAYS.to_string()));
}
