//! Seller ids, API hosts, and the prices at each seller.

use super::Seller;
use crate::price::Prices;
use crate::usage::Usage;

/// 2026-11-30T02:00:00Z, a Monday in the peak hours.
const PEAK: u64 = 1_796_004_000_000;

fn million_in_and_out() -> Usage {
    Usage {
        input_tokens: Some(1_000_000),
        output_tokens: Some(1_000_000),
        ..Usage::default()
    }
}

#[test]
fn only_the_exact_ids_of_the_deepseek_api_are_known() {
    for id in ["deepseek", "deepseek-official"] {
        assert!(Seller::from_id(id).is_some(), "{id}");
    }
    for id in [
        "alibaba-cn",
        "openrouter",
        "DeepSeek",
        "deepseek ",
        "deepseek-official-2",
        "deepsee",
        "",
    ] {
        assert_eq!(Seller::from_id(id), None, "{id:?}");
    }
}

#[test]
fn only_the_host_of_the_deepseek_api_gives_the_seller() {
    let deepseek = Seller::from_id("deepseek");
    for url in [
        "https://api.deepseek.com",
        "https://api.deepseek.com/anthropic",
        "https://API.DeepSeek.com/v1",
        "https://api.deepseek.com:443",
    ] {
        assert_eq!(Seller::from_base_url(url), deepseek, "{url}");
    }
    for url in [
        "https://api.deepseek.com.example.net",
        "https://example.net/api.deepseek.com",
        "https://user@evil.example/",
        "https://api.deepseek.com@evil.example/",
        "https://evil.example/?base=https://api.deepseek.com",
        "https://evil.example#@api.deepseek.com",
        "https://chat.api.deepseek.com",
        "https://deepseek.com",
        "https://api.openai.com",
        "api.deepseek.com",
        "not an address",
        "",
    ] {
        assert_eq!(Seller::from_base_url(url), None, "{url:?}");
    }
}

#[test]
fn a_deepseek_model_has_a_price_only_at_the_deepseek_api() {
    let p = Prices::default();
    let cost = |seller: &str| {
        let seller = Seller::from_id(seller);
        p.cost("deepseek-v4-pro", seller, &million_in_and_out(), PEAK)
    };
    // Peak: 2 x (0.66 + 1.98).
    for seller in ["deepseek", "deepseek-official"] {
        assert!((cost(seller).unwrap() - 5.28).abs() < 1e-9, "{seller}");
    }
    for seller in ["alibaba-cn", "openrouter"] {
        assert_eq!(cost(seller), None, "{seller}");
    }
    let none = p.cost("deepseek-v4-pro", None, &million_in_and_out(), PEAK);
    assert_eq!(none, None);
    for model in [
        "deepseek-flash",
        "deepseek-v4-flash",
        "deepseek-v4-flash-vision-exp",
        "deepseek-v4-pro",
    ] {
        assert_eq!(p.lookup(model, None), None, "{model}");
    }
}

#[test]
fn claude_and_gpt_rows_apply_at_each_seller() {
    let p = Prices::default();
    for model in ["claude-sonnet-5-5", "gpt-5.1"] {
        let plain = p.lookup(model, None);
        assert!(plain.is_some(), "{model}");
        assert_eq!(
            p.lookup(model, Seller::from_id("deepseek")),
            plain,
            "{model}"
        );
    }
}

#[test]
fn a_price_of_the_user_applies_at_each_seller_and_has_no_peak_price() {
    let json = r#"{"DeepSeek-V4-Pro":{"input":7,"cache_read":1,"cache_write":1,"output":1}}"#;
    let p = Prices::with_overrides(json).unwrap();
    for seller in ["deepseek", "deepseek-official", "openrouter"] {
        let seller = Seller::from_id(seller);
        let row = p.lookup("deepseek-v4-pro", seller).unwrap();
        assert_eq!(row.at_time(PEAK).input, 7.0, "{seller:?}");
        // The name of a seller row matches only the full model name.
        assert_eq!(p.lookup("deepseek/deepseek-v4-pro", seller), None);
    }
}

#[test]
fn a_shorter_price_of_the_user_does_not_replace_the_row_of_the_seller() {
    let json = r#"{"deepseek":{"input":7,"cache_read":1,"cache_write":1,"output":1}}"#;
    let p = Prices::with_overrides(json).unwrap();
    let input = |seller| p.lookup("deepseek-v4-pro", seller).unwrap().input;
    assert_eq!(input(None), 7.0);
    assert_eq!(input(Seller::from_id("deepseek")), 0.66);
}
