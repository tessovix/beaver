//! DeepSeek rows, exact names and peak hours.

use crate::price::Prices;
use crate::usage::Usage;

/// 2026-11-30T00:00:00Z, a Monday.
const MONDAY: u64 = 1_795_996_800_000;
const HOUR: u64 = 3_600_000;
const MINUTE: u64 = 60_000;

#[test]
fn deepseek_rows_have_the_off_peak_list_prices() {
    let rows = [
        ("deepseek-flash", [0.15, 0.003, 0.15, 0.60]),
        ("deepseek-v4-flash", [0.15, 0.003, 0.15, 0.60]),
        ("deepseek-v4-flash-vision-exp", [0.15, 0.003, 0.15, 0.60]),
        ("deepseek-v4-pro", [0.66, 0.022, 0.66, 1.98]),
        ("DeepSeek-V4-Pro", [0.66, 0.022, 0.66, 1.98]),
    ];
    let p = Prices::default();
    for (model, want) in rows {
        let got = p.lookup(model).unwrap().at_time(MONDAY);
        let got = [got.input, got.cache_read, got.cache_write, got.output];
        assert_eq!(got, want, "{model}");
    }
}

#[test]
fn a_deepseek_key_matches_only_the_full_model_name() {
    let p = Prices::default();
    for model in [
        "deepseek/deepseek-v4-pro",
        "deepseek-v4-pro-0801",
        "deepseek-v4-flash-fast",
        "accounts/x/models/deepseek-flash",
        "deepseek",
    ] {
        assert_eq!(p.lookup(model), None, "{model}");
    }
}

#[test]
fn deepseek_costs_two_times_more_in_the_peak_hours_of_a_weekday() {
    let input = |at: u64| {
        let row = Prices::default();
        row.lookup("deepseek-v4-pro").unwrap().at_time(at).input
    };
    for (at, want) in [
        (HOUR - MINUTE, 0.66),
        (HOUR - 1, 0.66),
        (HOUR, 1.32),
        (4 * HOUR - MINUTE, 1.32),
        (4 * HOUR - 1, 1.32),
        (4 * HOUR, 0.66),
        (6 * HOUR - 1, 0.66),
        (6 * HOUR, 1.32),
        (10 * HOUR - 1, 1.32),
        (10 * HOUR, 0.66),
    ] {
        assert_eq!(input(MONDAY + at), want, "{at}");
    }
    let day = 24 * HOUR;
    let at_two = MONDAY + 2 * HOUR;
    // Friday, Saturday, Sunday.
    assert_eq!(input(at_two - 3 * day), 1.32);
    assert_eq!(input(at_two - 2 * day), 0.66);
    assert_eq!(input(at_two - day), 0.66);
    // Tuesday to Friday after this Monday.
    for after in 1..5 {
        assert_eq!(input(at_two + after * day), 1.32, "{after}");
    }
}

#[test]
fn each_price_doubles_in_a_peak_hour_and_other_models_keep_their_price() {
    let p = Prices::default();
    let peak = MONDAY + 2 * HOUR;
    let flash = p.lookup("deepseek-v4-flash").unwrap().at_time(peak);
    let got = [
        flash.input,
        flash.cache_read,
        flash.cache_write,
        flash.output,
    ];
    assert_eq!(got, [0.30, 0.006, 0.30, 1.20]);
    let sonnet = *p.lookup("claude-sonnet-5-5").unwrap();
    assert_eq!(sonnet.at_time(peak), sonnet);
}

#[test]
fn the_proxy_cost_uses_the_time_of_the_request() {
    let u = Usage {
        input_tokens: Some(1_000_000),
        output_tokens: Some(1_000_000),
        ..Usage::default()
    };
    let cost = |at| Prices::default().cost("deepseek-v4-pro", &u, at).unwrap();
    assert!((cost(MONDAY) - 2.64).abs() < 1e-9);
    assert!((cost(MONDAY + HOUR) - 5.28).abs() < 1e-9);
}

#[test]
fn an_override_of_a_deepseek_row_has_no_peak_price() {
    let json = r#"{"deepseek-v4-pro":{"input":7,"cache_read":1,"cache_write":1,"output":1}}"#;
    let p = Prices::with_overrides(json).unwrap();
    let row = p.lookup("deepseek-v4-pro").unwrap();
    assert_eq!(row.at_time(MONDAY + HOUR).input, 7.0);
    assert_eq!(p.lookup("deepseek/deepseek-v4-pro"), None);
}
