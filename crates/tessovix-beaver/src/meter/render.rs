//! A [`Summary`] as plain text or JSON.

use std::fmt::Write as _;

use super::rows::{Group, Summary};

/// The summary as indented JSON.
pub fn to_json(summary: &Summary) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(summary)
}

/// The summary as a plain-text report.
pub fn to_text(summary: &Summary) -> String {
    let mut out = String::new();
    totals(&mut out, summary);
    token_types(&mut out, summary);
    groups(&mut out, summary);
    sessions(&mut out, summary);
    tools(&mut out, summary);
    footer(&mut out, summary);
    out
}

fn percent(share: f64) -> String {
    format!("{:.1}%", 100.0 * share)
}

fn money(cost: Option<f64>) -> String {
    cost.map_or_else(|| "-".to_owned(), |c| format!("${c:.4}"))
}

fn totals(out: &mut String, s: &Summary) {
    let t = &s.totals;
    let _ = writeln!(out, "sessions: {}", t.sessions);
    let _ = writeln!(out, "requests: {}", t.requests);
    let _ = writeln!(out, "user prompts: {}", t.user_prompts);
    let _ = writeln!(out, "cost: {}", money(Some(t.cost_usd)));
    let _ = writeln!(out, "cache hit share: {}", percent(s.cache_hit_share));
}

fn token_types(out: &mut String, s: &Summary) {
    let _ = writeln!(
        out,
        "\n{:<14}{:>16}{:>8}{:>14}{:>8}",
        "token type", "tokens", "share", "cost", "share"
    );
    for t in &s.token_types {
        let _ = writeln!(
            out,
            "{:<14}{:>16}{:>8}{:>14}{:>8}",
            t.name,
            t.tokens,
            percent(t.token_share),
            money(Some(t.cost_usd)),
            percent(t.cost_share)
        );
    }
}

/// The models, then the main sessions and the subagents.
fn groups(out: &mut String, s: &Summary) {
    let models = s.models.iter().map(|m| (m.model.as_str(), &m.group));
    group_table(out, "model", models);
    let sides = [("main", &s.main), ("subagents", &s.subagents)];
    group_table(out, "source", sides.into_iter());
}

fn group_table<'a>(
    out: &mut String,
    title: &str,
    rows: impl Iterator<Item = (&'a str, &'a Group)>,
) {
    let _ = writeln!(
        out,
        "\n{title:<28}{:>10}{:>16}{:>14}{:>10}",
        "requests", "tokens", "cost", "cache hit"
    );
    for (name, g) in rows {
        let _ = writeln!(
            out,
            "{name:<28}{:>10}{:>16}{:>14}{:>10}",
            g.requests,
            g.tokens,
            money(g.cost_usd),
            percent(g.cache_hit_share)
        );
    }
}

fn sessions(out: &mut String, s: &Summary) {
    let _ = writeln!(out, "\nsessions with the highest cost:");
    let _ = writeln!(
        out,
        "{:<10}{:>10}{:>9}{:>14}{:>11}{:>16}",
        "session", "requests", "prompts", "cost", "cache hit", "prompt/request"
    );
    for r in &s.top_sessions {
        let _ = writeln!(
            out,
            "{:<10}{:>10}{:>9}{:>14}{:>11}{:>16}",
            r.session,
            r.requests,
            r.prompts,
            money(r.cost_usd),
            percent(r.cache_hit_share),
            r.mean_prompt_tokens
        );
    }
}

fn tools(out: &mut String, s: &Summary) {
    let _ = writeln!(
        out,
        "\n{:<40}{:>8}{:>8}{:>20}",
        "tool", "calls", "errors", "est. result tokens"
    );
    for t in &s.tools {
        let _ = writeln!(
            out,
            "{:<40}{:>8}{:>8}{:>20}",
            t.name, t.calls, t.errors, t.est_result_tokens
        );
    }
    let _ = writeln!(out, "failure loops: {}", s.failure_loops);
}

fn footer(out: &mut String, s: &Summary) {
    let _ = writeln!(out, "\nfiles read: {}", s.files_read);
    if s.unreadable_files > 0 {
        let _ = writeln!(
            out,
            "unreadable files or directories: {}",
            s.unreadable_files
        );
    }
    let _ = writeln!(out, "skipped lines: {}", s.skipped_lines);
    if !s.unpriced_models.is_empty() {
        let names = s.unpriced_models.join(", ");
        let _ = writeln!(out, "models with no price: {names}");
    }
    if s.entry_cap_reached {
        let _ = writeln!(
            out,
            "WARNING: the entry limit was reached. The numbers are too low."
        );
    }
    if s.non_standard_speed_requests > 0 {
        let _ = writeln!(
            out,
            "NOTE: Requests with a non-standard speed: {}. Their price can be higher.",
            s.non_standard_speed_requests
        );
    }
    if s.multi_iteration_requests > 0 {
        let _ = writeln!(
            out,
            "NOTE: Requests with more than 1 iteration: {}. The meter uses the top level counters.",
            s.multi_iteration_requests
        );
    }
    let _ = writeln!(out, "NOTE: {}", s.note);
}
