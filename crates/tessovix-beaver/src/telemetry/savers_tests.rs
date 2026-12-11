#![allow(clippy::unwrap_used, reason = "test code")]
//! The saver part of the usage report. All data here is invented.

use serde_json::{Value, json};

use super::bucket::{cost_change, rework_change};
use super::payload::{Delegation, Machine, Payload};
use super::savers::{AbNumbers, EffortCounts, NoticeCounts, SaverFacts};
use super::view::View;
use super::*;
use crate::meter::Source;
use crate::price::Prices;
use crate::saver::{AbResult, ArmNumbers, EffortMode};

const NOW: i64 = 1_796_428_800;

fn savers_of(facts: SaverFacts) -> Value {
    let machine = Machine {
        savers: facts,
        delegation: Delegation::default(),
        ..Machine::default()
    };
    let view: View =
        serde_json::from_value(json!({"totals": {"requests": 0, "sessions": 0}})).unwrap();
    let payload = serde_json::to_value(Payload::build(&view, machine, NOW)).unwrap();
    payload["savers"].clone()
}

fn arm(sessions: u64, passed: u64, followed: u64, median: f64, rework: f64) -> ArmNumbers {
    ArmNumbers {
        sessions,
        passed,
        median_cost_usd: Some(median),
        rework_share: Some(rework),
        followed,
        ..ArmNumbers::default()
    }
}

#[test]
fn the_cost_change_steps_have_inclusive_lower_edges() {
    let cases = [
        (None, "unknown"),
        (Some(f64::NAN), "unknown"),
        (Some(-0.5), "below -30%"),
        (Some(-0.3001), "below -30%"),
        (Some(-0.30), "-30% to -15%"),
        (Some(-0.1501), "-30% to -15%"),
        (Some(-0.15), "-15% to 0%"),
        (Some(-0.0001), "-15% to 0%"),
        (Some(0.0), "0% to 15%"),
        (Some(0.1499), "0% to 15%"),
        (Some(0.15), "above 15%"),
        (Some(3.0), "above 15%"),
    ];
    for (change, label) in cases {
        assert_eq!(cost_change(change), label, "{change:?}");
    }
    // A ratio of 0.7 gives -0.30000000000000004: the rounding of floats keeps it on the edge.
    assert_eq!(cost_change(Some(0.7 / 1.0 - 1.0)), "-30% to -15%");
}

#[test]
fn the_rework_change_steps_have_inclusive_lower_edges() {
    let cases = [
        (None, "unknown"),
        (Some(-0.2), "below -10 pts"),
        (Some(-0.1001), "below -10 pts"),
        (Some(-0.10), "-10 to 0 pts"),
        (Some(-0.0001), "-10 to 0 pts"),
        (Some(0.0), "0 to 10 pts"),
        (Some(0.0999), "0 to 10 pts"),
        (Some(0.10), "above 10 pts"),
        (Some(0.5), "above 10 pts"),
    ];
    for (change, label) in cases {
        assert_eq!(rework_change(change), label, "{change:?}");
    }
    assert_eq!(rework_change(Some(0.3 - 0.2)), "above 10 pts");
}

#[test]
fn an_empty_report_has_the_notice_counts_and_no_ab() {
    let value = savers_of(SaverFacts::default());
    assert_eq!(
        value,
        json!({"notices": {"big": 0, "cold": 0, "followed_by_reset": 0},
            "effort": {"mode": "shadow", "advised": 0, "untested": 0, "no_advice": 0,
                "ab": null}})
    );
}

#[test]
fn the_ab_part_has_counts_steps_and_the_result_and_no_cost() {
    let facts = SaverFacts {
        notices: NoticeCounts {
            big: 4,
            cold: 2,
            followed_by_reset: 1,
        },
        mode: EffortMode::Ab,
        effort: EffortCounts {
            advised: 9,
            untested: 3,
            no_advice: 5,
        },
        ab: Some(AbNumbers {
            show: arm(6, 31, 4, 0.5, 0.2),
            control: arm(7, 30, 0, 1.0, 0.15),
            result: AbResult::Cheaper,
        }),
    };
    let value = savers_of(facts);
    assert_eq!(
        value["notices"],
        json!({"big": 4, "cold": 2, "followed_by_reset": 1})
    );
    let effort = &value["effort"];
    assert_eq!(effort["mode"], "ab");
    assert_eq!(
        (
            effort["advised"].clone(),
            effort["untested"].clone(),
            effort["no_advice"].clone()
        ),
        (json!(9), json!(3), json!(5))
    );
    assert_eq!(
        effort["ab"],
        json!({"show": {"sessions": 6, "passed": 31, "followed": 4},
            "control": {"sessions": 7, "passed": 30, "followed": 0},
            "cost_change": "below -30%", "rework_change": "0 to 10 pts",
            "result": "cheaper"})
    );
    assert!(!value.to_string().contains("usd") && !value.to_string().contains("0.5"));
}

#[test]
fn a_missing_arm_median_gives_unknown_steps() {
    let facts = SaverFacts {
        mode: EffortMode::Ab,
        ab: Some(AbNumbers::default()),
        ..SaverFacts::default()
    };
    let ab = &savers_of(facts)["effort"]["ab"];
    assert_eq!(ab["cost_change"], "unknown");
    assert_eq!(ab["rework_change"], "unknown");
    assert_eq!(ab["result"], "running");
}

#[test]
fn a_count_above_the_safe_integer_is_capped() {
    let facts = SaverFacts {
        notices: NoticeCounts {
            big: u64::MAX,
            ..NoticeCounts::default()
        },
        ..SaverFacts::default()
    };
    assert_eq!(savers_of(facts)["notices"]["big"], 9_007_199_254_740_991u64);
}

fn collect_in(dir: &std::path::Path, mode: EffortMode) -> Value {
    let source = Source::new(vec![dir.join("logs")], Prices::default());
    let payload = collect(&Inputs {
        source: &source,
        home: None,
        data: Some(dir),
        unix_seconds: NOW,
        effort_mode: mode,
    });
    serde_json::to_value(&payload).unwrap()
}

fn shadow_event(
    ts_ms: u64,
    advised: bool,
    untested: bool,
    arm: Option<crate::saver::Arm>,
) -> crate::saver::ShadowEvent {
    use crate::meter::Effort;
    use crate::saver::{Advice, NoAdvice, ShadowEvent};
    let result = if advised {
        Ok(Advice {
            from: Effort::High,
            to: Effort::Medium,
            cost_ratio: (!untested).then_some(2.0),
        })
    } else {
        Err(NoAdvice::NoStats)
    };
    let event = ShadowEvent::new(ts_ms, "h".repeat(64), Some(Effort::High), &result);
    match arm {
        Some(arm) => event.with_arm(arm, false),
        None => event,
    }
}

#[test]
fn the_collect_counts_only_the_events_of_the_report_week() {
    let dir = std::env::temp_dir().join(format!("beaver-savers-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let now_ms = NOW as u64 * 1000;
    let day = 86_400_000;
    for event in [
        shadow_event(now_ms - day, true, false, None),
        shadow_event(now_ms - 2 * day, true, true, None),
        shadow_event(now_ms - 3 * day, false, false, None),
        // Older than 7 days: not in the week.
        shadow_event(now_ms - 8 * day, true, false, None),
    ] {
        crate::saver::append_shadow(&crate::saver::shadow_path(&dir), &event).unwrap();
    }
    let value = collect_in(&dir, EffortMode::Shadow);
    let effort = &value["savers"]["effort"];
    assert_eq!(effort["mode"], "shadow");
    assert_eq!(
        (
            effort["advised"].clone(),
            effort["untested"].clone(),
            effort["no_advice"].clone()
        ),
        (json!(2), json!(1), json!(1))
    );
    assert!(effort["ab"].is_null());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_ab_part_shows_for_the_mode_ab_or_for_an_event_with_an_arm() {
    let dir = std::env::temp_dir().join(format!("beaver-savers-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(collect_in(&dir, EffortMode::Shadow)["savers"]["effort"]["ab"].is_null());
    let ab = collect_in(&dir, EffortMode::Ab)["savers"]["effort"]["ab"].clone();
    assert_eq!(ab["result"], "running");
    assert_eq!(ab["show"]["passed"], 0);
    let event = shadow_event(
        NOW as u64 * 1000,
        true,
        false,
        Some(crate::saver::Arm::Show),
    );
    crate::saver::append_shadow(&crate::saver::shadow_path(&dir), &event).unwrap();
    let ab = collect_in(&dir, EffortMode::Shadow)["savers"]["effort"]["ab"].clone();
    assert_eq!(ab["control"]["sessions"], 0);
    std::fs::remove_dir_all(&dir).ok();
}
