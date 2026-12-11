#![allow(clippy::unwrap_used, reason = "test code")]
//! The arm of a session, the advice lines, and the records of the A/B test. All data is invented.

use super::*;
use crate::meter::Effort;

#[test]
fn an_even_last_hex_digit_is_show_and_an_odd_digit_is_control() {
    for digit in ['0', '2', '4', '6', '8', 'a', 'c', 'e', 'A'] {
        assert_eq!(arm_of(&format!("ff{digit}")), Arm::Show, "{digit}");
    }
    for digit in ['1', '3', '5', '7', '9', 'b', 'd', 'f', 'B'] {
        assert_eq!(arm_of(&format!("00{digit}")), Arm::Control, "{digit}");
    }
}

#[test]
fn a_hash_with_no_hex_digit_at_the_end_is_control() {
    assert_eq!(arm_of(""), Arm::Control);
    assert_eq!(arm_of("abcg"), Arm::Control);
    assert_eq!(arm_of("abc0 "), Arm::Control);
}

#[test]
fn the_arm_is_stable_for_a_session() {
    let hash = "9f3a2c";
    assert_eq!(arm_of(hash), arm_of(hash));
}

#[test]
fn a_tested_advice_shows_the_ratio_with_one_decimal() {
    let advice = Advice {
        from: Effort::High,
        to: Effort::Medium,
        cost_ratio: Some(2.0),
    };
    assert_eq!(
        advice_line(&advice),
        "Beaver: tasks here cost about 2.0x more at high than at medium. Try /effort medium."
    );
}

#[test]
fn an_untested_advice_asks_for_a_measure() {
    let advice = Advice {
        from: Effort::Xhigh,
        to: Effort::High,
        cost_ratio: None,
    };
    assert_eq!(
        advice_line(&advice),
        "Beaver: no numbers for high effort here yet. Try /effort high to measure it."
    );
}

#[test]
fn the_mode_ab_is_accepted_and_the_plan_text_has_the_four_parts() {
    assert_eq!(EffortMode::parse("ab"), Ok(EffortMode::Ab));
    assert_eq!(EffortMode::Ab.name(), "ab");
    assert!(EffortMode::Ab.records() && EffortMode::Shadow.records() && !EffortMode::Off.records());
    for part in ["Show", "Control", "Stop rule", "No extra runs"] {
        assert!(PLAN_TEXT.contains(part), "{part}");
    }
}

#[test]
fn old_lines_read_and_new_fields_are_skipped_when_empty() {
    let old = r#"{"ts_ms":1,"session":"s","current":"high","advised":"medium","reason":null}"#;
    let event: ShadowEvent = serde_json::from_str(old).unwrap();
    assert_eq!((event.arm, event.shown), (None, false));
    let line = serde_json::to_string(&event).unwrap();
    assert!(!line.contains("arm") && !line.contains("shown"), "{line}");
    let shown = event.with_arm(Arm::Show, true);
    let line = serde_json::to_string(&shown).unwrap();
    assert!(line.contains(r#""arm":"show""#) && line.contains(r#""shown":true"#));
    assert_eq!(serde_json::from_str::<ShadowEvent>(&line).unwrap(), shown);
}
