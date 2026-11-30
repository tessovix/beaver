//! DeepSeek rows, exact names, peak hours and holidays.

use crate::meter::time::{format_utc, parse_utc_ms};
use crate::price::{Prices, Seller};
use crate::usage::Usage;

/// 2026-11-30T00:00:00Z, a Monday.
const MONDAY: u64 = 1_795_996_800_000;
const HOUR: u64 = 3_600_000;
const MINUTE: u64 = 60_000;

fn deepseek() -> Option<&'static Seller> {
    Seller::from_id("deepseek")
}

/// The input price of `deepseek-v4-pro` at the DeepSeek API at 02:00 UTC of `date`.
fn at_two(date: &str) -> f64 {
    let at = parse_utc_ms(&format!("{date}T02:00:00Z")).unwrap();
    let row = Prices::default()
        .lookup("deepseek-v4-pro", deepseek())
        .unwrap();
    row.at_time(at).input
}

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
        let got = p.lookup(model, deepseek()).unwrap().at_time(MONDAY);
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
        assert_eq!(p.lookup(model, deepseek()), None, "{model}");
    }
}

#[test]
fn deepseek_costs_two_times_more_in_the_peak_hours_of_a_weekday() {
    let input = |at: u64| {
        let row = Prices::default();
        let row = row.lookup("deepseek-v4-pro", deepseek()).unwrap();
        row.at_time(at).input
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
    let flash = p.lookup("deepseek-v4-flash", deepseek()).unwrap();
    let flash = flash.at_time(peak);
    let got = [
        flash.input,
        flash.cache_read,
        flash.cache_write,
        flash.output,
    ];
    assert_eq!(got, [0.30, 0.006, 0.30, 1.20]);
    let sonnet = p.lookup("claude-sonnet-5-5", None).unwrap();
    assert_eq!(sonnet.at_time(peak), sonnet);
}

#[test]
fn the_proxy_cost_uses_the_time_of_the_request() {
    let u = Usage {
        input_tokens: Some(1_000_000),
        output_tokens: Some(1_000_000),
        ..Usage::default()
    };
    let cost = |at| {
        let prices = Prices::default();
        prices.cost("deepseek-v4-pro", deepseek(), &u, at).unwrap()
    };
    assert!((cost(MONDAY) - 2.64).abs() < 1e-9);
    assert!((cost(MONDAY + HOUR) - 5.28).abs() < 1e-9);
}

#[test]
fn a_holiday_is_off_peak_and_the_next_normal_weekday_is_in_peak() {
    // Thursday 2026-10-01 is a holiday. Thursday 2026-10-08 is not.
    assert_eq!(at_two("2026-10-01"), 0.66);
    assert_eq!(at_two("2026-10-08"), 1.32);
}

#[test]
fn the_first_and_the_last_holiday_of_each_list_are_off_peak() {
    for (holiday, next) in [
        ("2026-01-01", "2026-01-05"),
        ("2026-10-07", "2026-10-08"),
        ("2027-01-01", "2027-01-04"),
        ("2027-10-07", "2027-10-08"),
    ] {
        assert_eq!(at_two(holiday), 0.66, "{holiday}");
        assert_eq!(at_two(next), 1.32, "{next}");
    }
    // The whole UTC day is off-peak, also in the second window and at its limits.
    let row = Prices::default()
        .lookup("deepseek-v4-pro", deepseek())
        .unwrap();
    for time in ["01:00:00", "03:59:59", "06:00:00", "09:59:59"] {
        let at = parse_utc_ms(&format!("2026-10-07T{time}Z")).unwrap();
        assert_eq!(row.at_time(at).input, 0.66, "{time}");
    }
}

#[test]
fn only_the_listed_weekdays_of_2026_and_2027_are_off_peak() {
    let listed = "\
        2026: 01-01 01-02 02-16 02-17 02-18 02-19 02-20 02-23 04-06 05-01 05-04 05-05 06-19 \
        09-25 10-01 10-02 10-05 10-06 10-07 \
        2027: 01-01 02-05 02-08 02-09 02-10 02-11 02-12 04-05 05-03 05-04 05-05 06-09 09-15 \
        10-01 10-04 10-05 10-06 10-07";
    let mut year = "";
    let mut want = Vec::new();
    for word in listed.split_whitespace() {
        match word.strip_suffix(':') {
            Some(next) => year = next,
            None => want.push(format!("{year}-{word}")),
        }
    }
    let first = parse_utc_ms("2026-01-01T00:00:00Z").unwrap() / 1000;
    let mut off_peak = Vec::new();
    // 730 days: 2026 and 2027.
    for day in 0..730 {
        let date = format_utc(first + day * 86_400)[..10].to_owned();
        let weekday = (first / 86_400 + day + 3) % 7;
        if weekday < 5 && at_two(&date) == 0.66 {
            off_peak.push(date);
        }
    }
    assert_eq!(off_peak, want);
}

#[test]
fn a_working_weekend_stays_off_peak() {
    // Saturdays that are working days in China.
    for date in ["2026-02-14", "2026-10-10"] {
        assert_eq!(at_two(date), 0.66, "{date}");
    }
}

#[test]
fn a_year_with_no_list_has_no_holiday() {
    // A Wednesday and a Monday on the national day of China.
    for date in ["2025-10-01", "2028-10-02"] {
        assert_eq!(at_two(date), 1.32, "{date}");
    }
}
