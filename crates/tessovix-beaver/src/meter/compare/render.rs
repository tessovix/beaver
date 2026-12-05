//! The text and the JSON of `compare`.

use std::fmt::Write as _;

use super::{Change, Compare, Metric, Side};
use crate::meter::render::money;

/// The result as indented JSON.
pub fn to_json(compare: &Compare) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(compare)
}

/// A signed percent, or "-" if there is none.
fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |p| format!("{p:+.1}%"))
}

fn usd_line(out: &mut String, label: &str, metric: &Metric) {
    let _ = writeln!(
        out,
        "{label}: before {}, after {}, change {:+.4} ({})",
        money(Some(metric.before)),
        money(Some(metric.after)),
        metric.change,
        percent(metric.change_percent)
    );
}

fn change_section(out: &mut String, change: &Change) {
    let _ = writeln!(out, "\nmedian per user prompt:");
    usd_line(out, "cost (USD)", &change.usd_per_prompt);
    let [low, high] = change.interval_usd;
    let _ = writeln!(
        out,
        "95% interval of the change in cost: {low:+.4} to {high:+.4} USD ({} to {})",
        percent(change.interval_percent.map(|p| p[0])),
        percent(change.interval_percent.map(|p| p[1]))
    );
    usd_line(out, "cache read (USD)", &change.cache_read_usd_per_prompt);
    usd_line(out, "cache write (USD)", &change.cache_write_usd_per_prompt);
    usd_line(out, "output (USD)", &change.output_usd_per_prompt);
    let tokens = &change.tokens_per_prompt;
    let _ = writeln!(
        out,
        "tokens (all types): before {:.0}, after {:.0}, change {:+.0} ({})",
        tokens.before,
        tokens.after,
        tokens.change,
        percent(tokens.change_percent)
    );
    let _ = writeln!(
        out,
        "A fall of tokens is not a fall of cost: compare the two percents."
    );
}

fn side_section(out: &mut String, name: &str, side: &Side) {
    let shares: Vec<String> = side
        .model_share
        .iter()
        .map(|s| format!("{} {:.1}%", s.family, 100.0 * s.share))
        .collect();
    let startup = side
        .median_startup_tokens
        .map_or_else(|| "-".to_owned(), |n| n.to_string());
    let _ = writeln!(
        out,
        "{name}: {} sessions, median requests {:.1}, median startup tokens {startup}",
        side.usable_sessions, side.median_requests
    );
    let _ = writeln!(out, "  models: {}", shares.join(", "));
    let _ = writeln!(
        out,
        "  excluded: other model {}, no prompt {}, no price {}",
        side.excluded_other_model, side.excluded_no_prompt, side.excluded_unpriced
    );
}

/// The result as a plain-text report.
pub fn to_text(compare: &Compare) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "compare since {} (00:00 UTC)", compare.since);
    let model = compare.model.as_deref().unwrap_or("-");
    let _ = writeln!(out, "model kept: {model}");
    let _ = writeln!(out, "verdict: {}", compare.verdict);
    if compare.weak {
        let _ = writeln!(
            out,
            "WEAK: a side has fewer than {} usable sessions. Do not trust these numbers.",
            compare.minimum_sessions
        );
    }
    if let Some(change) = &compare.change {
        change_section(&mut out, change);
    }
    let _ = writeln!(out, "\nconfounders:");
    side_section(&mut out, "before", &compare.before);
    side_section(&mut out, "after", &compare.after);
    let _ = writeln!(
        out,
        "excluded, on both sides of the date: {} sessions",
        compare.straddling_sessions
    );
    let _ = writeln!(out, "{}", compare.note);
    out
}
