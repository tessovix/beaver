//! The startup of a session: the prompt of its first request, before any work.
//!
//! Definitions:
//! - The startup request of a session is its first request that is not from a subagent. "First"
//!   is the lowest `ts_ms`. On a tie, the request with fewer prompt tokens, then the lower model
//!   name, then the lower token counts (in the order of `Tokens`), wins. The tie rule is fixed:
//!   the record map has no order.
//! - The startup tokens are the prompt tokens of that request: new input, cache read, cache write.
//! - A session with no main request, or with no prompt tokens in its first one, is skipped.
//!   The output counts the skipped sessions.
//! - Percentiles use the nearest rank on the sorted list: rank = ceil(p * n), counted from 1.
//!
//! The output holds counts, USD, and fixed text. It holds no session id and no path.
//! The records keep no working directory, so the output has no list of projects.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde::Serialize;

use super::collect::Records;
use super::parse::Request;
use super::render::money;
use super::summary::cost_of;
use crate::price::Prices;

mod configured;
pub(super) mod listings;
mod unused;

pub(super) use configured::read_file;
pub use configured::{
    beaver_plugin_enabled, configured_server_count, enabled_plugin_count, home_dir,
};
pub(super) use listings::{UnusedListings, section as listings_section};
pub(super) use unused::UnusedMcp;

/// Advice that the logs prove: it holds no number.
const NOTE: &str = "The first request holds the fixed load of the agent: system prompt, tool \
     lists, skills, and instructions. Beaver does not change your files. To lower it, remove what \
     you do not use, and keep instruction files short. In Claude Code, the connectors of claude.ai \
     also load in each session: the setting disableClaudeAiConnectors stops them.";

/// The startup numbers of one meter run.
#[derive(Debug, Serialize)]
pub(super) struct Startup {
    /// Sessions with a startup request that has prompt tokens.
    pub(super) sessions: u64,
    /// Sessions that have no startup request, or a startup request with no prompt tokens.
    pub(super) skipped_sessions: u64,
    /// Startup tokens: the 10th percentile (nearest rank).
    pub(super) p10_tokens: u64,
    /// Startup tokens: the median (nearest rank).
    pub(super) median_tokens: u64,
    /// Startup tokens: the 90th percentile (nearest rank).
    pub(super) p90_tokens: u64,
    pub(super) max_tokens: u64,
    /// List cost of the startup requests that have a cost.
    pub(super) startup_cost_usd: f64,
    /// Startup requests that have no price and no recorded cost.
    pub(super) unpriced_startup_requests: u64,
    /// ESTIMATE, not a measure. For each session: startup tokens times the later main requests
    /// of the session, at the cache read price of each later request. It assumes that the startup
    /// prefix stays in each later prompt. A later request with no price adds nothing.
    pub(super) prefix_reread_usd_estimate: f64,
    /// (`startup_cost_usd` + `prefix_reread_usd_estimate`) over the total cost.
    /// `None` if the total cost is 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) share_of_cost: Option<f64>,
    pub(super) note: &'static str,
}

/// The startup numbers of `records`. `None` if no session counts. `total_cost_usd` is the total
/// cost of the run.
pub(super) fn of_records(
    records: &Records,
    prices: &Prices,
    total_cost_usd: f64,
) -> Option<Startup> {
    let mut sessions: BTreeMap<&str, Vec<&Request>> = BTreeMap::new();
    for request in records.requests() {
        let main = sessions.entry(&request.session).or_default();
        if !request.subagent {
            main.push(request);
        }
    }
    let mut tokens = Vec::new();
    let mut startup_cost_usd = 0.0;
    let mut unpriced = 0;
    let mut reread = 0.0;
    let mut skipped = 0;
    for mut main in sessions.into_values() {
        main.sort_by(|a, b| order(a).cmp(&order(b)));
        let Some((first, later)) = main.split_first() else {
            skipped += 1;
            continue;
        };
        let prompt = first.tokens.prompt();
        if prompt == 0 {
            skipped += 1;
            continue;
        }
        tokens.push(prompt);
        match cost_of(prices, first) {
            Some(cost) => startup_cost_usd += cost.total(),
            None => unpriced += 1,
        }
        let per_million: f64 = later
            .iter()
            .filter_map(|r| cache_read_price(prices, r))
            .sum();
        reread += prompt as f64 * per_million / 1_000_000.0;
    }
    tokens.sort_unstable();
    let max_tokens = *tokens.last()?;
    Some(Startup {
        sessions: tokens.len() as u64,
        skipped_sessions: skipped,
        p10_tokens: nearest_rank(&tokens, 10),
        median_tokens: nearest_rank(&tokens, 50),
        p90_tokens: nearest_rank(&tokens, 90),
        max_tokens,
        startup_cost_usd,
        unpriced_startup_requests: unpriced,
        prefix_reread_usd_estimate: reread,
        share_of_cost: (total_cost_usd > 0.0).then(|| (startup_cost_usd + reread) / total_cost_usd),
        note: NOTE,
    })
}

/// The sort key of the startup request: time, prompt tokens, model, and all token counts. The
/// last part makes the order total for each number of the output: two requests with the same key
/// give the same numbers, so the record map order cannot change the result.
pub(super) fn order(request: &Request) -> (u64, u64, &str, [u64; 5]) {
    (
        request.ts_ms,
        request.tokens.prompt(),
        &request.model,
        request.tokens.0,
    )
}

/// USD per million cache read tokens of the request. `None` if the model has no price.
fn cache_read_price(prices: &Prices, request: &Request) -> Option<f64> {
    let price = prices.lookup(&request.model, request.seller)?;
    let price = price
        .at_time(request.ts_ms)
        .for_prompt(request.tokens.prompt());
    Some(price.cache_read)
}

/// The value at the nearest rank of `percent` in a sorted, not empty list.
pub(super) fn nearest_rank(sorted: &[u64], percent: usize) -> u64 {
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

/// The startup block of the text report.
pub(super) fn section(out: &mut String, startup: Option<&Startup>) {
    let Some(s) = startup else {
        return;
    };
    let _ = writeln!(out, "\nstartup (first request of each session):");
    let _ = writeln!(
        out,
        "sessions: {} (skipped: {})",
        s.sessions, s.skipped_sessions
    );
    let _ = writeln!(
        out,
        "prompt tokens: p10 {}, median {}, p90 {}, max {}",
        s.p10_tokens, s.median_tokens, s.p90_tokens, s.max_tokens
    );
    let _ = writeln!(
        out,
        "cost of the first requests: {} (without price: {})",
        money(Some(s.startup_cost_usd)),
        s.unpriced_startup_requests
    );
    let _ = writeln!(
        out,
        "prefix read again (estimate): {}",
        money(Some(s.prefix_reread_usd_estimate))
    );
    if let Some(share) = s.share_of_cost {
        let _ = writeln!(
            out,
            "share of the total cost (estimate): {:.1}%",
            100.0 * share
        );
    }
    let _ = writeln!(out, "{}", s.note);
}

/// The configured MCP servers under `home` with no counted call in `records`. `None` if there is
/// none. `read` reads the configuration files.
pub(super) fn unused_mcp(
    records: &Records,
    home: &Path,
    read: configured::Reader,
) -> Option<UnusedMcp> {
    let servers = configured::configured_servers(home, read);
    let calls = records
        .tool_uses
        .values()
        .filter(|call| call.counted)
        .map(|call| call.name.as_str());
    UnusedMcp::new(unused::unused_servers(&servers, calls))
}

/// The skills and agents of `records` with no use. `None` if there is none.
pub(super) fn unused_listings(
    records: &Records,
    startup: Option<&Startup>,
) -> Option<UnusedListings> {
    listings::unused_listings(&records.listings, startup.map(|s| s.median_tokens))
}

/// The unused MCP block of the text report.
pub(super) fn unused_section(out: &mut String, unused: Option<&UnusedMcp>) {
    let Some(u) = unused else {
        return;
    };
    let _ = writeln!(
        out,
        "\nConfigured MCP servers with no call in this period: {}",
        u.servers.join(", ")
    );
    let _ = writeln!(out, "{}", u.note);
}

#[cfg(test)]
mod tests;
