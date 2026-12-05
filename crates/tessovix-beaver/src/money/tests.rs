#![allow(clippy::unwrap_used, reason = "test code")]

use std::io::Write as _;

use serde_json::{Value, json};

use super::*;

const NOW: u64 = 100 * DAY_MS;

fn prices() -> Prices {
    Prices::default()
}

/// A profile row as the proxy writes it. `extra` replaces or adds fields.
fn profile(extra: Value) -> Vec<u8> {
    let mut row = json!({
        "ts": NOW - 1000, "model": "claude-sonnet-4", "status": 200, "route": "frontier",
        "cost_usd": 1.0, "input_tokens": 100, "output_tokens": 10
    });
    for (key, value) in extra.as_object().unwrap() {
        row[key] = value.clone();
    }
    serde_json::to_vec(&row).unwrap()
}

fn report(rows: &[Vec<u8>], calls: &[Value], reference: Option<&str>, fee: Option<f64>) -> Report {
    let table = prices();
    let mut tally = Tally::new(NOW - 7 * DAY_MS, &table, reference);
    for row in rows {
        tally.add_profile_line(row);
    }
    for call in calls {
        tally.add_delegation_line(&serde_json::to_vec(call).unwrap());
    }
    tally.finish(7, Some((30.0, 2)), reference.map(str::to_owned), fee)
}

fn saved<'a>(report: &'a Report, source: &str) -> &'a Saved {
    report.saved.iter().find(|s| s.source == source).unwrap()
}

#[test]
fn used_counts_proxy_delegation_and_unpriced_requests() {
    let rows = [
        profile(json!({})),
        profile(json!({"cost_usd": 0.5})),
        profile(json!({"cost_usd": null})),
        // An error has no price, but it is not a request with no price.
        profile(json!({"cost_usd": null, "status": 500})),
        // The local model is not a cost of the proxy.
        profile(json!({"route": "local", "cost_usd": 0.0})),
        // Older than the period.
        profile(json!({"ts": NOW - 8 * DAY_MS})),
    ];
    let calls = [
        json!({"time_ms": NOW, "status": "ok", "cost_usd": 0.25}),
        json!({"time_ms": NOW, "status": "ok", "cost_usd": null}),
        json!({"time_ms": NOW, "status": "error", "cost_usd": null}),
        // A pass or fail line is not a call.
        json!({"id": "x", "passed": true, "time_ms": NOW}),
    ];
    let r = report(&rows, &calls, None, None);
    assert_eq!(
        r.proxy,
        Used {
            requests: 4,
            cost_usd: 1.5,
            unpriced_requests: 1,
            failed: 1
        }
    );
    assert_eq!(
        r.delegation,
        Used {
            requests: 3,
            cost_usd: 0.25,
            unpriced_requests: 1,
            failed: 0
        }
    );
    assert_eq!(r.agent_logs.unwrap().unpriced_requests, 2);
}

#[test]
fn saved_has_one_row_for_each_source_and_no_total() {
    let r = report(&[], &[], None, None);
    let names: Vec<_> = r.saved.iter().map(|s| s.source).collect();
    assert_eq!(
        names,
        [
            "prompt_cache",
            "free_and_local",
            "cheaper_provider",
            "subscription",
            "beaver_saver"
        ]
    );
    assert!(r.saved.iter().all(|s| s.usd.is_none()));
    assert_eq!(saved(&r, "beaver_saver").note, "unknown. No saver exists.");
}

#[test]
fn cache_and_cheaper_provider_sum_the_differences() {
    let rows = [
        profile(json!({"uncached_cost_usd": 3.0, "list_cost_usd": 4.0})),
        // The cache cost more here: the value is negative and it shows.
        profile(json!({"uncached_cost_usd": 0.5, "list_cost_usd": null})),
        // The local model has no value for these sources.
        profile(json!({"route": "local", "cost_usd": 0.0, "uncached_cost_usd": 9.0})),
        // No cost: no difference.
        profile(json!({"cost_usd": null, "uncached_cost_usd": 9.0})),
    ];
    let r = report(&rows, &[], None, None);
    let cache = saved(&r, "prompt_cache");
    assert_eq!((cache.usd, cache.requests), (Some(1.5), 2));
    let cheaper = saved(&r, "cheaper_provider");
    assert_eq!((cheaper.usd, cheaper.requests), (Some(3.0), 1));
}

#[test]
fn free_and_local_rows_get_the_price_of_the_reference_model() {
    let rows = [
        // 1M input tokens at 3.0 USD for each million.
        profile(json!({"cost_usd": 0.0, "input_tokens": 1_000_000, "output_tokens": 0})),
        profile(json!({"route": "local", "cost_usd": 0.0, "input_tokens": 0,
            "output_tokens": 1_000_000})),
        // An error is not free work.
        profile(json!({"cost_usd": 0.0, "status": 429})),
        profile(json!({"cost_usd": 2.0})),
    ];
    let calls = [
        json!({"time_ms": NOW, "status": "ok", "cost_usd": 0.0,
            "input_tokens": 1_000_000, "output_tokens": 0}),
        json!({"time_ms": NOW, "status": "error", "cost_usd": 0.0, "input_tokens": 5}),
    ];
    let r = report(&rows, &calls, Some("sonnet"), None);
    let free = saved(&r, "free_and_local");
    assert_eq!(free.requests, 3);
    assert!((free.usd.unwrap() - (3.0 + 15.0 + 3.0)).abs() < 1e-9);
    assert_eq!(r.reference_model.as_deref(), Some("sonnet"));
}

#[test]
fn free_value_is_unknown_without_a_usable_reference_model() {
    let rows = [profile(json!({"cost_usd": 0.0}))];
    let none = report(&rows, &[], None, None);
    assert_eq!(saved(&none, "free_and_local").usd, None);
    assert!(saved(&none, "free_and_local").note.contains("Select"));
    let no_price = report(&rows, &[], Some("not-in-table"), None);
    assert!(saved(&no_price, "free_and_local").note.contains("no price"));
}

#[test]
fn subscription_is_list_value_minus_the_fee_for_the_days() {
    let r = report(&[], &[], None, Some(60.0));
    // 30 USD list value, minus 60 USD for 7 of 30 days (14 USD).
    assert!((saved(&r, "subscription").usd.unwrap() - 16.0).abs() < 1e-9);
    let no_fee = report(&[], &[], None, None);
    assert_eq!(saved(&no_fee, "subscription").usd, None);
    let no_logs = Tally::new(0, &prices(), None).finish(7, None, None, Some(1.0));
    assert_eq!(saved(&no_logs, "subscription").usd, None);
    assert!(no_logs.agent_logs.is_none());
}

fn script_row(script: &str, chars: u64, tokens: u64) -> Vec<u8> {
    profile(
        json!({"script": script, "script_chars": chars, "input_tokens": tokens,
        "cache_read_tokens": 0, "output_tokens": 0}),
    )
}

#[test]
fn script_table_compares_with_the_english_rate() {
    let rows = [
        script_row("latin", 100, 25),
        script_row("latin", 100, 25),
        // 1 token for each character: 0.75 above the English rate of 0.25.
        script_row("cjk", 100, 100),
        profile(json!({"script": "cjk", "script_chars": 0})),
        profile(json!({"script": "cjk", "script_chars": 10, "status": 500})),
        profile(json!({})),
    ];
    let r = report(&rows, &[], None, None);
    assert_eq!(r.english_tokens_per_char, Some(0.25));
    let latin = &r.scripts[0];
    assert_eq!(
        (latin.script, latin.requests, latin.chars),
        (Script::Latin, 2, 200)
    );
    assert!(latin.extra_cost_usd.unwrap().abs() < 1e-12);
    let cjk = &r.scripts[1];
    assert_eq!(
        (cjk.script, cjk.requests, cjk.tokens),
        (Script::Cjk, 1, 100)
    );
    assert!((cjk.tokens_per_char - 1.0).abs() < 1e-12);
    // 75 extra tokens at 3.0 USD for each million.
    assert!((cjk.extra_cost_usd.unwrap() - 75.0 * 3.0 / 1e6).abs() < 1e-12);
}

#[test]
fn script_extra_cost_is_unknown_without_an_english_row_or_a_price() {
    let no_english = report(&[script_row("cjk", 10, 20)], &[], None, None);
    assert_eq!(no_english.english_tokens_per_char, None);
    assert_eq!(no_english.scripts[0].extra_cost_usd, None);
    let rows = [
        script_row("latin", 10, 5),
        profile(
            json!({"script": "cyrillic", "script_chars": 10, "model": "llama-3",
            "input_tokens": 30}),
        ),
    ];
    let r = report(&rows, &[], None, None);
    assert_eq!(r.scripts[1].script, Script::Cyrillic);
    assert_eq!(r.scripts[1].extra_cost_usd, None);
}

#[test]
fn lines_that_are_not_valid_do_not_count() {
    let table = prices();
    let mut tally = Tally::new(0, &table, None);
    for line in [&b""[..], b"not json", b"{\"ts\": 1}", b"[1]"] {
        tally.add_profile_line(line);
        tally.add_delegation_line(line);
    }
    let r = tally.finish(1, None, None, None);
    assert_eq!((r.proxy.requests, r.delegation.requests), (0, 0));
}

#[test]
fn the_reader_reads_lines_skips_long_lines_and_accepts_a_missing_file() {
    let dir = std::env::temp_dir().join(format!("beaver-money-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rows.jsonl");
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(b"one\n").unwrap();
    file.write_all(&vec![b'x'; 2 * 1024 * 1024]).unwrap();
    file.write_all(b"\ntwo\nthree").unwrap();
    drop(file);
    let mut seen = Vec::new();
    for_each_line(&path, |line| {
        seen.push(String::from_utf8_lossy(line).into_owned())
    })
    .unwrap();
    assert_eq!(seen, ["one", "two", "three"]);
    for_each_line(&dir.join("none"), |_| panic!("no line")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failed_counts_proxy_rows_with_an_error_status_only() {
    let rows = [
        profile(json!({"status": 200})),
        profile(json!({"status": 399})),
        profile(json!({"status": 401})),
        profile(json!({"status": 400})),
        // The local model is not a request of the proxy.
        profile(json!({"route": "local", "status": 500})),
    ];
    let calls = [json!({"time_ms": NOW, "status": "error", "cost_usd": null})];
    let r = report(&rows, &calls, None, None);
    assert_eq!((r.proxy.requests, r.proxy.failed), (4, 2));
    assert_eq!(r.delegation.failed, 0);
    assert_eq!(r.agent_logs.as_ref().unwrap().failed, 0);
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["proxy"]["failed"], 2);
    assert_eq!(json["proxy"]["requests"], 4);
}

#[test]
fn the_shadow_row_has_no_usd_and_carries_the_difference_in_its_note() {
    let row = Saved::subagent_shadow(Some((1.015, 2)));
    assert_eq!(
        (row.source, row.usd, row.requests),
        ("subagent_shadow", None, 2)
    );
    assert!(row.note.contains("1.0150 USD less"), "{}", row.note);
    let worse = Saved::subagent_shadow(Some((-0.5, 1)));
    assert!(worse.note.contains("0.5000 USD more"), "{}", worse.note);
    let none = Saved::subagent_shadow(None);
    assert_eq!((none.usd, none.requests), (None, 0));
    assert!(none.note.starts_with("unknown."));
}
