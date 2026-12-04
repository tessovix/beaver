//! A [`Breakdown`] as plain text or JSON.

use std::fmt::Write as _;

use super::super::render::money;
use super::{Breakdown, ContentRow, Detail};

const NOT_AVAILABLE: &str = "not available";

/// The breakdown as indented JSON.
pub fn to_json(breakdown: &Breakdown) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(breakdown)
}

/// The breakdown as a plain-text report.
pub fn to_text(breakdown: &Breakdown) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "agent: {}", breakdown.agent);
    let _ = writeln!(out, "user prompts: {}", breakdown.user_prompts);
    let loops = breakdown
        .failure_loops
        .map_or_else(|| NOT_AVAILABLE.to_owned(), |n| n.to_string());
    let _ = writeln!(out, "failure loops: {loops}");
    match &breakdown.detail {
        Some(detail) => parts(&mut out, detail),
        None => {
            let _ = writeln!(
                out,
                "large reads, repeated reads, images and documents, failure loop cost, turns, \
                 compaction: {NOT_AVAILABLE}"
            );
        }
    }
    if breakdown.entry_cap_reached {
        let _ = writeln!(
            out,
            "WARNING: the entry limit was reached. The numbers are too low."
        );
    }
    let _ = writeln!(out, "NOTE: {}", breakdown.note);
    out
}

fn parts(out: &mut String, detail: &Detail) {
    let _ = writeln!(
        out,
        "\n{:<28}{:>10}{:>16}{:>14}",
        "part", "count", "est. tokens", "est. cost"
    );
    let rows = [
        ("large reads (5000+ tokens)", &detail.large_reads),
        ("repeated reads", &detail.repeated_reads),
    ];
    for (name, row) in rows {
        content(out, name, row);
    }
    let media = &detail.images_and_documents;
    let count = media.images + media.documents;
    let _ = writeln!(
        out,
        "{:<28}{count:>10}{:>16}{:>14}",
        "images and documents",
        media.tokens,
        money(media.cost_usd)
    );
    let _ = writeln!(
        out,
        "  images: {}, documents: {}",
        media.images, media.documents
    );
    let failure = &detail.failure_loop;
    let _ = writeln!(
        out,
        "{:<28}{:>10}{:>16}{:>14}",
        "failure loop (requests)",
        failure.requests,
        "-",
        money(failure.cost_usd)
    );
    let _ = writeln!(
        out,
        "\n{:<28}{:>10}{:>10}{:>14}",
        "turn length", "turns", "requests", "cost"
    );
    for turn in &detail.turns {
        let _ = writeln!(
            out,
            "{:<28}{:>10}{:>10}{:>14}",
            turn.length,
            turn.turns,
            turn.requests,
            money(turn.cost_usd)
        );
    }
    let c = &detail.compaction;
    let _ = writeln!(
        out,
        "\ncompactions: {} (with token counts: {}), tokens before: {}, tokens after: {}",
        c.count, c.measured, c.tokens_before, c.tokens_after
    );
    match &detail.estimate_check {
        Some(check) => {
            let _ = writeln!(
                out,
                "checked: estimate / measured prompt growth = {:.2} ({} pairs of requests)",
                check.ratio, check.pairs
            );
        }
        None => {
            let _ = writeln!(out, "not checked: no measured prompt growth");
        }
    }
}

fn content(out: &mut String, name: &str, row: &ContentRow) {
    let _ = writeln!(
        out,
        "{name:<28}{:>10}{:>16}{:>14}",
        row.count,
        row.tokens,
        money(row.cost_usd)
    );
}
