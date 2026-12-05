//! Startup numbers. All data here is invented. Expected numbers come from the price table:
//! "sonnet" is input 3, cache read 0.30, cache write 3.75, output 15 USD per million tokens.

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::of_records;
use crate::meter::render::{to_json, to_text};
use crate::meter::summary::summarize;
use crate::meter::tests::{assistant, collect};
use crate::price::Prices;

const SONNET: &str = "claude-sonnet-4";

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A request of `session` at second `second`: new input, cache read, output.
fn request(session: &str, id: &str, model: &str, second: u32, tokens: [u64; 3]) -> Value {
    let usage = json!({"input_tokens": tokens[0], "cache_read_input_tokens": tokens[1],
        "output_tokens": tokens[2]});
    let mut line = assistant(session, id, model, usage);
    line["timestamp"] = json!(format!("2026-11-20T10:00:{second:02}.000Z"));
    line
}

fn subagent(mut line: Value) -> Value {
    line["isSidechain"] = json!(true);
    line
}

/// Five sessions. The numbers in the comments are USD times 1e6 (price per million tokens times
/// tokens).
fn lines() -> Vec<Value> {
    vec![
        // A: subagent at second 0 (ignored). Startup at second 1: 1000 + 59000 = 60000 tokens,
        // cost 1000*3 + 59000*0.3 + 100*15 = 22200. Two later requests.
        subagent(request("sa", "a0", SONNET, 0, [1000, 0, 0])),
        request("sa", "a1", SONNET, 1, [1000, 59_000, 100]),
        request("sa", "a2", SONNET, 2, [100, 60_000, 50]),
        request("sa", "a3", SONNET, 3, [100, 60_000, 50]),
        // B: one request, 20000 tokens, cost 20000*3 + 10*15 = 60150. No later request.
        request("sb", "b1", SONNET, 1, [20_000, 0, 10]),
        // C: tie at second 1. The request with fewer tokens (50000) is the startup, cost
        // 50000*3 + 20*15 = 150300. The other one (100000 tokens) is a later request.
        request("sc", "c1", SONNET, 1, [100_000, 0, 20]),
        request("sc", "c2", SONNET, 1, [50_000, 0, 20]),
        // D: a model with no price: 80000 tokens, no cost.
        request("sd", "d1", "mystery-1", 1, [80_000, 0, 5]),
        // E: only a subagent: skipped.
        subagent(request("se", "e1", SONNET, 1, [500, 0, 0])),
    ]
}

#[test]
fn startup_numbers_match_the_hand_computation() {
    let records = collect(&lines());
    let total = 0.575_55;
    let s = of_records(&records, &Prices::default(), total).expect("startup");
    // Startup tokens sorted: 20000, 50000, 60000, 80000. Nearest rank, n = 4:
    // p10 -> ceil(0.4) = 1, median -> ceil(2) = 2, p90 -> ceil(3.6) = 4.
    assert_eq!((s.sessions, s.skipped_sessions), (4, 1));
    assert_eq!(s.p10_tokens, 20_000);
    assert_eq!(s.median_tokens, 50_000);
    assert_eq!(s.p90_tokens, 80_000);
    assert_eq!(s.max_tokens, 80_000);
    // 22200 + 60150 + 150300 = 232650 -> 0.23265 USD. D has no price.
    assert!(
        close(s.startup_cost_usd, 0.232_65),
        "{}",
        s.startup_cost_usd
    );
    assert_eq!(s.unpriced_startup_requests, 1);
    // A: 60000 * 2 * 0.30 = 36000. C: 50000 * 1 * 0.30 = 15000. Total 0.051 USD.
    assert!(close(s.prefix_reread_usd_estimate, 0.051));
    // Total cost by hand: A 3000+22200+19050+19050 = 63300, B 60150, C 300300+150300, D none,
    // E 500*3 = 1500. Sum 575550 -> 0.57555. Share (232650 + 51000) / 575550.
    let share = s.share_of_cost.expect("share");
    assert!(close(share, 283_650.0 / 575_550.0), "{share}");
}

#[test]
fn the_summary_holds_the_same_total_cost_as_the_hand_sum() {
    let s = summarize(&collect(&lines()), &Prices::default());
    assert!(close(s.totals.cost_usd, 0.575_55), "{}", s.totals.cost_usd);
    assert_eq!(s.startup.expect("startup").sessions, 4);
}

#[test]
fn no_session_gives_no_startup() {
    assert!(of_records(&collect(&[]), &Prices::default(), 0.0).is_none());
    let only_subagent = [subagent(request("s", "a", SONNET, 1, [10, 0, 0]))];
    assert!(of_records(&collect(&only_subagent), &Prices::default(), 0.0).is_none());
    let s = summarize(&collect(&only_subagent), &Prices::default());
    assert!(!to_json(&s).expect("json").contains("startup"));
}

#[test]
fn a_session_with_no_prompt_tokens_is_skipped() {
    let lines = [request("s", "a", SONNET, 1, [0, 0, 7])];
    assert!(of_records(&collect(&lines), &Prices::default(), 1.0).is_none());
}

#[test]
fn no_share_when_the_total_cost_is_zero() {
    let lines = [request("s", "a", "mystery-1", 1, [10, 0, 0])];
    let s = of_records(&collect(&lines), &Prices::default(), 0.0).expect("startup");
    assert!(s.share_of_cost.is_none());
    assert!(close(s.prefix_reread_usd_estimate, 0.0));
}

#[test]
fn the_output_holds_no_path_and_no_session_id() {
    let s = summarize(&collect(&lines()), &Prices::default());
    let json = to_json(&s).expect("json");
    let text = to_text(&s, &TimeZone::UTC);
    assert!(json.contains("\"startup\""));
    assert!(text.contains("startup (first request of each session)"));
    assert!(text.contains("(estimate)"));
    for output in [json, text] {
        assert!(!output.contains("/work"), "{output}");
    }
}

#[test]
fn a_tie_on_time_prompt_and_model_gives_the_same_startup_each_run() {
    // Both requests have the same second, the same 100 prompt tokens, and the same model. They
    // differ only in the output tokens. The lower token counts win: the one with 0 output. Its
    // cost by hand: 100 * 3 = 300 -> 0.0003 USD. The record map order is random for each run.
    let lines = [
        request("s", "a", SONNET, 1, [100, 0, 5]),
        request("s", "b", SONNET, 1, [100, 0, 0]),
    ];
    for _ in 0..50 {
        let s = of_records(&collect(&lines), &Prices::default(), 1.0).expect("startup");
        assert!(close(s.startup_cost_usd, 0.000_3), "{}", s.startup_cost_usd);
    }
}

mod unused_mcp {
    use std::fs;

    use super::super::{read_file, unused_mcp, unused_section};
    use super::*;

    const FAKE_TOKEN: &str = "tok-FAKE-0123456789-secret";

    fn tool_line(session: &str, id: &str, tool: &str) -> Value {
        let mut line = request(session, id, SONNET, 1, [10, 0, 1]);
        line["message"]["content"] =
            json!([{"type": "tool_use", "id": format!("t-{id}"), "name": tool, "input": {}}]);
        line
    }

    fn home() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("beaver-mcp-out-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let claude = format!(
            r#"{{"mcpServers":{{"used":{{"env":{{"K":"{FAKE_TOKEN}"}}}},"idle":{{"url":"http://h/{FAKE_TOKEN}"}}}}}}"#
        );
        fs::write(dir.join(".claude.json"), claude).unwrap();
        dir
    }

    #[test]
    fn lists_idle_server_in_text_and_json_without_values() {
        let home = home();
        let records = collect(&[tool_line("s1", "a1", "mcp__used__go")]);
        let unused = unused_mcp(&records, &home, &read_file);
        let mut text = String::new();
        unused_section(&mut text, unused.as_ref());
        assert!(text.contains("no call in this period: idle\n"), "{text}");
        assert!(text.contains("lowers it"));
        assert!(!text.contains('$'));
        let json = serde_json::to_string(&unused).unwrap();
        assert!(json.contains("\"servers\":[\"idle\"]"), "{json}");
        for out in [&text, &json] {
            assert!(!out.contains(FAKE_TOKEN) && !out.contains("http://"));
            assert!(!out.contains(home.to_str().unwrap()));
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn shows_nothing_when_all_servers_have_calls() {
        let home = home();
        let records = collect(&[
            tool_line("s1", "a1", "mcp__used__go"),
            tool_line("s1", "a2", "mcp__idle__go"),
        ]);
        assert!(unused_mcp(&records, &home, &read_file).is_none());
        let mut text = String::new();
        unused_section(&mut text, None);
        assert!(text.is_empty());
        fs::remove_dir_all(home).unwrap();
    }
}
