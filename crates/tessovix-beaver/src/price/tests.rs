//! Price table rules.

use super::*;

#[test]
fn longest_substring_wins() {
    let p = Prices::default();
    assert_eq!(
        p.lookup("gpt-5-mini-2025", None).map(|x| x.input),
        Some(0.25)
    );
    assert_eq!(p.lookup("gpt-5.1-codex", None).map(|x| x.input), Some(1.25));
    assert_eq!(
        p.lookup("claude-opus-4-5", None).map(|x| x.output),
        Some(25.0)
    );
    assert_eq!(
        p.lookup("claude-opus-5-5", None).map(|x| x.output),
        Some(20.0)
    );
    assert_eq!(
        p.lookup("claude-sonnet-5-5", None).map(|x| x.cache_read),
        Some(0.10)
    );
}

#[test]
fn unknown_model_is_none() {
    let u = Usage {
        input_tokens: Some(10),
        ..Usage::default()
    };
    assert_eq!(Prices::default().cost("llama-3", None, &u, 0), None);
}

#[test]
fn cost_sums_all_buckets() {
    let u = Usage {
        input_tokens: Some(1_000_000),
        cache_read_tokens: Some(1_000_000),
        cache_write_tokens: Some(1_000_000),
        output_tokens: Some(1_000_000),
        error: None,
    };
    let c = Prices::default()
        .cost("claude-sonnet-4", None, &u, 0)
        .unwrap();
    assert!((c - (3.0 + 0.3 + 3.75 + 15.0)).abs() < 1e-9);
    assert_eq!(
        Prices::default().cost("sonnet", None, &Usage::default(), 0),
        None
    );
}

#[test]
fn haiku_5_costs_five_times_more_above_100k_prompt_tokens() {
    // The prompt is new input + cache read + cache write. Output does not count.
    let usage = |input| Usage {
        input_tokens: Some(input),
        cache_read_tokens: Some(60_000),
        cache_write_tokens: Some(20_000),
        output_tokens: Some(1_000_000),
        error: None,
    };
    let cost = |u: Usage| {
        Prices::default()
            .cost("claude-haiku-5-5", None, &u, 0)
            .unwrap()
    };
    let at_limit = (20_000.0 * 0.10 + 60_000.0 * 0.01 + 20_000.0 * 0.125) / 1e6 + 0.50;
    assert!((cost(usage(20_000)) - at_limit).abs() < 1e-9);
    let above = (20_001.0 * 0.50 + 60_000.0 * 0.05 + 20_000.0 * 0.625) / 1e6 + 2.50;
    assert!((cost(usage(20_001)) - above).abs() < 1e-9);
}

#[test]
fn other_models_and_plain_overrides_have_one_price() {
    let p = Prices::default();
    let sonnet = p.lookup("claude-sonnet-5-5", None).unwrap();
    assert_eq!(sonnet.for_prompt(900_000), sonnet);
    let json = r#"{"haiku-5":{"input":1,"cache_read":1,"cache_write":1,"output":1}}"#;
    let p = Prices::with_overrides(json).unwrap();
    let haiku = p.lookup("claude-haiku-5-5", None).unwrap();
    assert_eq!(haiku.for_prompt(900_000), haiku);
}

#[test]
fn override_replaces_and_adds() {
    let json = r#"{"sonnet":{"input":1,"cache_read":1,"cache_write":1,"output":1},
                   "Llama":{"input":0,"cache_read":0,"cache_write":0,"output":0}}"#;
    let p = Prices::with_overrides(json).unwrap();
    assert_eq!(p.lookup("claude-sonnet", None).map(|x| x.input), Some(1.0));
    assert_eq!(p.lookup("llama-3", None).map(|x| x.output), Some(0.0));
    assert_eq!(p.lookup("claude-haiku", None).map(|x| x.input), Some(1.0));
    assert!(Prices::with_overrides("nope").is_err());
}

#[test]
fn load_reads_file_and_survives_garbage() {
    let dir = std::env::temp_dir().join(format!("beaver-price-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PRICES_FILE), "garbage").unwrap();
    assert!(Prices::load(&dir).lookup("opus", None).is_some());
    std::fs::write(
        dir.join(PRICES_FILE),
        r#"{"opus":{"input":9,"cache_read":0,"cache_write":0,"output":0}}"#,
    )
    .unwrap();
    assert_eq!(
        Prices::load(&dir).lookup("opus", None).map(|x| x.input),
        Some(9.0)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn gpt_rows_have_the_list_prices() {
    // [input, cached input, cache write, output] in USD per million tokens.
    let rows = [
        ("gpt-6.2-astra", [8.0, 0.40, 10.0, 40.0]),
        ("gpt-6.2-sol", [2.0, 0.10, 2.5, 10.0]),
        ("gpt-6.1-sol", [2.0, 0.10, 2.5, 10.0]),
        ("gpt-6.1-terra", [1.0, 0.05, 1.25, 5.0]),
        ("gpt-6-astra", [10.0, 1.0, 12.5, 50.0]),
        ("gpt-6-sol", [2.0, 0.20, 2.5, 10.0]),
        ("gpt-6-luna", [0.10, 0.01, 0.125, 0.50]),
        ("gpt-5.6-sol", [5.0, 0.50, 6.25, 30.0]),
        ("gpt-5.6-terra", [2.0, 0.20, 2.5, 12.0]),
        ("gpt-5.6-luna", [0.20, 0.02, 0.25, 1.20]),
        ("gpt-5.5", [5.0, 0.50, 5.0, 30.0]),
        ("gpt-5.5-pro", [30.0, 30.0, 30.0, 180.0]),
        ("gpt-5.4", [2.5, 0.25, 2.5, 15.0]),
        ("gpt-5.4-pro", [30.0, 30.0, 30.0, 180.0]),
        ("gpt-5.4-mini", [0.75, 0.075, 0.75, 4.5]),
        ("gpt-5.4-nano", [0.20, 0.02, 0.20, 1.25]),
        ("gpt-5.3-codex", [1.75, 0.175, 1.75, 14.0]),
        ("gpt-5.2", [1.75, 0.175, 1.75, 14.0]),
        ("gpt-5.2-pro", [21.0, 21.0, 21.0, 168.0]),
        ("gpt-5.1", [1.25, 0.125, 1.25, 10.0]),
        ("gpt-5", [1.25, 0.125, 1.25, 10.0]),
        ("gpt-5-mini", [0.25, 0.025, 0.25, 2.0]),
        ("gpt-5-nano", [0.05, 0.005, 0.05, 0.40]),
        ("gpt-5-pro", [15.0, 15.0, 15.0, 120.0]),
    ];
    let p = Prices::default();
    for (model, want) in rows {
        let got = p.lookup(model, None).unwrap();
        let got = [got.input, got.cache_read, got.cache_write, got.output];
        assert_eq!(got, want, "{model}");
    }
}

#[test]
fn only_the_large_gpt_models_have_a_long_prompt_tier() {
    let p = Prices::default();
    let long = |model: &str| p.lookup(model, None).unwrap().long_prompt;
    let tier = LongPrompt {
        above_tokens: 272_000,
        factor: 2.0,
        output_factor: Some(1.5),
    };
    for model in [
        "gpt-6.2-astra",
        "gpt-6.2-sol",
        "gpt-6.1-sol",
        "gpt-6.1-terra",
        "gpt-6-astra",
        "gpt-6-sol",
        "gpt-6-luna",
        "gpt-5.6-sol",
        "gpt-5.6-terra",
        "gpt-5.6-luna",
        "gpt-5.5",
        "gpt-5.5-pro",
        "gpt-5.4",
        "gpt-5.4-pro",
    ] {
        assert_eq!(long(model), Some(tier), "{model}");
    }
    for model in [
        "gpt-5.4-mini",
        "gpt-5.4-nano",
        "gpt-5.3-codex",
        "gpt-5.2",
        "gpt-5.2-pro",
        "gpt-5.1",
        "gpt-5",
        "gpt-5-mini",
        "gpt-5-nano",
        "gpt-5-pro",
    ] {
        assert_eq!(long(model), None, "{model}");
    }
}

#[test]
fn a_long_gpt_prompt_costs_more_above_272k_tokens() {
    let usage = |input| Usage {
        input_tokens: Some(input),
        cache_read_tokens: Some(60_000),
        cache_write_tokens: Some(12_000),
        output_tokens: Some(1_000_000),
        error: None,
    };
    let cost = |u: Usage| Prices::default().cost("gpt-6.2-sol", None, &u, 0).unwrap();
    // 272,000 prompt tokens: 0.40 + 0.006 + 0.03 + 10.
    assert!((cost(usage(200_000)) - 10.436).abs() < 1e-9);
    // 272,001 prompt tokens: 0.800004 + 0.012 + 0.06 + 15.
    assert!((cost(usage(200_001)) - 15.872_004).abs() < 1e-9);
}

#[test]
fn a_newer_gpt_version_does_not_get_an_older_price() {
    let p = Prices::default();
    for model in ["gpt-5.7", "GPT-5.7-codex", "gpt-6.3-sol"] {
        assert_eq!(p.lookup(model, None), None, "{model}");
    }
    let input = |model: &str| p.lookup(model, None).map(|x| x.input);
    assert_eq!(input("gpt-5.1-codex"), Some(1.25));
    assert_eq!(input("openai/gpt-5-2026-01-01"), Some(1.25));
    assert_eq!(input("gpt-5."), Some(1.25));
    // The rule is for GPT keys only.
    assert_eq!(input("claude-opus-5.5"), Some(4.0));
}

#[test]
fn a_price_file_without_an_output_factor_uses_one_factor() {
    let row = |extra: &str| {
        let json = format!(
            r#"{{"m":{{"input":1,"cache_read":1,"cache_write":1,"output":1,
                "long_prompt":{{"above_tokens":10,"factor":3{extra}}}}}}}"#
        );
        let p = Prices::with_overrides(&json).unwrap();
        let long = p.lookup("m", None).unwrap().for_prompt(11);
        (long.input, long.cache_read, long.cache_write, long.output)
    };
    assert_eq!(row(""), (3.0, 3.0, 3.0, 3.0));
    assert_eq!(row(r#","output_factor":2"#), (3.0, 3.0, 3.0, 2.0));
}

#[test]
fn a_gpt_size_does_not_get_the_price_of_the_large_model() {
    let p = Prices::default();
    for model in [
        "gpt-5.1-codex-mini",
        "gpt-6.1-sol-pro",
        "gpt-5.2-nano",
        "gpt-5.10",
    ] {
        assert_eq!(p.lookup(model, None), None, "{model}");
    }
    assert_eq!(
        p.lookup("gpt-5-mini-2025", None).map(|x| x.input),
        Some(0.25)
    );
    assert_eq!(p.lookup("gpt-5.4-nano", None).map(|x| x.input), Some(0.20));
    assert_eq!(
        p.lookup("gpt-5-2025-08-07", None).map(|x| x.input),
        Some(1.25)
    );
}

fn usage(input: u64, read: u64, write: u64, output: u64) -> Usage {
    Usage {
        input_tokens: Some(input),
        cache_read_tokens: Some(read),
        cache_write_tokens: Some(write),
        output_tokens: Some(output),
        error: None,
    }
}

#[test]
fn uncached_cost_puts_all_prompt_tokens_at_the_input_price() {
    let price = Prices::default().lookup("claude-sonnet-4", None).unwrap();
    let u = usage(1_000_000, 1_000_000, 1_000_000, 1_000_000);
    let c = price.uncached_cost(&u, 0).unwrap();
    assert!((c - (3.0 * 3.0 + 15.0)).abs() < 1e-9);
    // A cache write costs more than the input price, so the result can be negative.
    let write_only = usage(0, 0, 1_000_000, 0);
    let saved = price.uncached_cost(&write_only, 0).unwrap() - price.cost(&write_only, 0).unwrap();
    assert!(saved < 0.0);
    assert_eq!(price.uncached_cost(&Usage::default(), 0), None);
}

#[test]
fn row_costs_list_cost_rules() {
    let prices = Prices::default();
    let u = usage(1_000_000, 0, 0, 0);
    let cheap = Price::flat([0.5, 0.0, 0.0, 1.0]);
    let costs = row_costs(
        &prices,
        None,
        Some(cheap),
        "anthropic/Claude-Sonnet-4",
        &u,
        0,
    );
    assert_eq!(costs.cost, Some(0.5));
    assert_eq!(costs.list, Some(3.0));
    assert_eq!(costs.uncached, Some(0.5));
    // Other model family: no list cost.
    let other = row_costs(&prices, None, Some(cheap), "vendor/glm-5", &u, 0);
    assert_eq!((other.cost, other.list), (Some(0.5), None));
    // No provider price: the cost already is the list cost.
    let direct = row_costs(&prices, None, None, "claude-sonnet-4", &u, 0);
    assert_eq!((direct.cost, direct.list), (Some(3.0), None));
    // A cost of 0 has no list cost.
    let free = row_costs(&prices, None, Some(Price::flat([0.0; 4])), "gpt-5", &u, 0);
    assert_eq!((free.cost, free.list), (Some(0.0), None));
    // No usage: nothing.
    let none = row_costs(&prices, None, Some(cheap), "gpt-5", &Usage::default(), 0);
    assert_eq!(none, RowCosts::default());
}
