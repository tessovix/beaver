//! A [`Summary`] as plain text or JSON.

use std::fmt::Write as _;

use jiff::tz::TimeZone;

use super::carry;
use super::gaps;
use super::heatmap;
use super::nudges;
use super::parse::UNKNOWN;
use super::route_shadow;
use super::rows::{Group, Summary};
use super::startup;
use super::time::format_utc;

/// The summary as indented JSON.
pub fn to_json(summary: &Summary) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(summary)
}

/// The summary as a plain-text report. `zone` is the time zone of the weekdays and hours.
pub fn to_text(summary: &Summary, zone: &TimeZone) -> String {
    let mut out = String::new();
    totals(&mut out, summary);
    token_types(&mut out, summary);
    groups(&mut out, summary);
    startup::section(&mut out, summary.startup.as_ref());
    startup::unused_section(&mut out, summary.unused_mcp.as_ref());
    startup::listings_section(&mut out, summary.unused_listings.as_ref());
    carry::section(&mut out, summary.carry.as_ref());
    gaps::section(&mut out, summary.idle_gaps.as_ref());
    nudges::section(&mut out, summary.nudges.as_ref());
    shadow(&mut out, summary);
    route_shadow::section(&mut out, summary.route_shadow.as_ref());
    sessions(&mut out, summary);
    tools(&mut out, summary);
    heatmap::section(&mut out, &summary.hours, zone);
    quota(&mut out, summary);
    footer(&mut out, summary);
    out
}

fn percent(share: f64) -> String {
    format!("{:.1}%", 100.0 * share)
}

pub(super) fn money(cost: Option<f64>) -> String {
    cost.map_or_else(|| "-".to_owned(), |c| format!("${c:.4}"))
}

/// A count, or "-" if the logs do not record it.
fn known(count: Option<u64>) -> String {
    count.map_or_else(|| "-".to_owned(), |n| n.to_string())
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
    if s.recorded_cost_usd > 0.0 {
        let _ = writeln!(
            out,
            "Cost that the agent recorded (no split by type): {}",
            money(Some(s.recorded_cost_usd))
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

/// The shadow of the subagents: a calculation only.
fn shadow(out: &mut String, s: &Summary) {
    let Some(shadow) = &s.subagent_shadow else {
        return;
    };
    let _ = writeln!(
        out,
        "\nsubagent shadow (cheaper model){:>12}{:>14}{:>14}{:>14}",
        "requests", "actual", "shadow", "difference"
    );
    for r in &shadow.rows {
        let _ = writeln!(
            out,
            "{:<32}{:>12}{:>14}{:>14}{:>14}",
            format!("{} -> {}", r.from, r.to),
            r.requests,
            money(Some(r.actual_usd)),
            money(Some(r.shadow_usd)),
            money(Some(r.difference_usd))
        );
    }
    let _ = writeln!(
        out,
        "{:<32}{:>12}{:>14}{:>14}{:>14}",
        "total",
        shadow.requests,
        money(Some(shadow.actual_usd)),
        money(Some(shadow.shadow_usd)),
        money(Some(shadow.difference_usd))
    );
    if shadow.skipped_requests > 0 {
        let _ = writeln!(out, "skipped (no price): {}", shadow.skipped_requests);
    }
    let _ = writeln!(out, "NOTE: {}", shadow.note);
    if let Some(hint) = shadow.hint {
        let _ = writeln!(out, "HINT: {hint}");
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
            t.name,
            t.calls,
            known(t.errors),
            t.est_result_tokens
        );
    }
    let _ = writeln!(out, "failure loops: {}", known(s.failure_loops));
    hook_denied(out, s);
}

/// One block for each quota snapshot.
fn quota(out: &mut String, s: &Summary) {
    for q in &s.quota {
        let _ = writeln!(out, "\nquota (observed {})", format_utc(q.observed_at));
        let plan = q.plan.as_deref().unwrap_or(UNKNOWN);
        let _ = writeln!(out, "limit: {}, plan: {plan}", q.limit);
        let _ = writeln!(
            out,
            "{:<10}{:>10}{:>8}{:>24}",
            "window", "minutes", "used", "resets"
        );
        for w in &q.windows {
            let reset = w.resets_at.map_or_else(|| "-".to_owned(), format_utc);
            let _ = writeln!(
                out,
                "{:<10}{:>10}{:>8}{reset:>24}",
                w.window,
                known(w.window_minutes),
                format!("{:.1}%", w.used_percent),
            );
        }
    }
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
    if s.compressed_files > 0 {
        let _ = writeln!(
            out,
            "NOTE: Compressed log files that Beaver did not read: {}. The numbers can be too low.",
            s.compressed_files
        );
    }
    if !s.unpriced_models.is_empty() {
        let names = s.unpriced_models.join(", ");
        let _ = writeln!(out, "models with no price: {names}");
    }
    if let Some(note) = s.seller_note {
        let _ = writeln!(out, "NOTE: {note}");
    }
    if s.saved_only_requests > 0 {
        let _ = writeln!(
            out,
            "NOTE: Requests in saved hours: their logs are gone or changed: {}. The other numbers \
             come from the logs only.",
            s.saved_only_requests
        );
    }
    if let Some(note) = s.history_note {
        let _ = writeln!(out, "NOTE: {note}");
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

/// The calls that a hook blocked, with the count for each tool. Omitted if there is none.
fn hook_denied(out: &mut String, s: &Summary) {
    if s.hook_denied_calls == 0 {
        return;
    }
    let mut tools: Vec<_> = s.tools.iter().filter(|t| t.hook_denied > 0).collect();
    tools.sort_by(|a, b| b.hook_denied.cmp(&a.hook_denied).then(a.name.cmp(&b.name)));
    let list: Vec<String> = tools
        .iter()
        .map(|t| format!("{} {}", t.name, t.hook_denied))
        .collect();
    let _ = writeln!(
        out,
        "calls blocked by a hook: {} ({})",
        s.hook_denied_calls,
        list.join(", ")
    );
}
