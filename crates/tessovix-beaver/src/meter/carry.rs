//! The carry cost of tool results: what a result costs while it stays in the context.
//!
//! Definitions:
//! - Only main requests count (`subagent == false`). A tool result of a subagent line is skipped.
//!   Requests of one session are sorted like in `startup`: time, then the fixed tie rule.
//! - A tool result enters the context at the first main request of its session with a time
//!   after the time of the result line (strictly later).
//! - A reset is a main request whose prompt tokens (new input, cache read, cache write) are
//!   below 50% of the previous main request of the session: a compact or a clear. A result
//!   that enters at a reset is skipped: the old context is gone.
//! - `remaining` of a result is the number of main requests after the entry request, up to the
//!   next reset. The count stops before the reset.
//! - Carry cost of one result = tokens * (write + remaining * read) / 1e6 USD. Tokens are
//!   characters / 4 (an estimate). The prices are the row of the model of the entry request.
//!   The write price is a mix of the 5 minute write price and the 1 hour write price (twice the
//!   input price). The mix uses the share of 1 hour write tokens in the main requests of the
//!   session.
//! - A result whose entry request has no price adds nothing. The output counts it in
//!   `unpriced_results`.
//! - Rows group by tool name. Built-in names stay. An MCP tool is `mcp tool`. Any other name
//!   (a skill, a name that the meter does not know) is `other`.
//!
//! - The `Bash` row also shows by program (see `program`). A result with more than 2,000 tokens
//!   is a large result.
//!
//! The output holds counts, USD, program names, and fixed text. It holds no session id, no path,
//! and no command argument.

mod bash;
pub(super) mod program;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use self::bash::{BashPrograms, ProgramSums};
use super::collect::Records;
use super::parse::Request;
use super::render::money;
use super::startup::order;
use super::summary::WRITE_1H_FACTOR;
use crate::price::{Price, Prices};

/// Most rows in the output.
const TOP_ROWS: usize = 10;
const CHARS_PER_TOKEN: u64 = 4;
/// Group name of the MCP tools.
const MCP_GROUP: &str = "mcp tool";
/// Group name of the shell tool.
const BASH_GROUP: &str = "Bash";
/// Group name of the tools that are not built in.
const OTHER_GROUP: &str = "other";
/// Prefix of the name of an MCP tool.
const MCP_PREFIX: &str = "mcp__";
/// The tool names of the agents that the output shows as they are.
const BUILT_IN: [&str; 19] = [
    "Agent",
    "AskUserQuestion",
    "Bash",
    "BashOutput",
    "Edit",
    "ExitPlanMode",
    "Glob",
    "Grep",
    "KillShell",
    "LS",
    "MultiEdit",
    "NotebookEdit",
    "NotebookRead",
    "Read",
    "Task",
    "TodoWrite",
    "WebFetch",
    "WebSearch",
    "Write",
];

/// The fixed note.
const NOTE: &str = "This is an estimate and an upper bound of what a cut could save. A cut of \
     output that forces one more call can cost more than it saves. Beaver does not change any \
     file.";

/// One group of tool results.
#[derive(Debug, Serialize)]
pub(super) struct CarryRow {
    /// The tool name, `mcp tool`, or `other`.
    pub(super) name: String,
    pub(super) calls: u64,
    /// ESTIMATE: characters of the results divided by 4.
    pub(super) result_tokens: u64,
    pub(super) carry_cost_usd: f64,
    /// `carry_cost_usd` over `total_usd`.
    pub(super) share: f64,
    pub(super) mean_remaining_requests: f64,
}

/// The carry cost of one meter run.
#[derive(Debug, Serialize)]
pub(super) struct Carry {
    /// The groups with the highest cost.
    pub(super) rows: Vec<CarryRow>,
    /// Carry cost of all groups, also those that are not in `rows`.
    pub(super) total_usd: f64,
    /// `total_usd` over the total cost of the run. `None` if the total cost is 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) share_of_cost: Option<f64>,
    /// Results whose entry request has no price.
    pub(super) unpriced_results: u64,
    pub(super) note: &'static str,
    /// The `Bash` row by program. `None` if no `Bash` result has a cost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bash_programs: Option<BashPrograms>,
}

/// The main requests of each session, in the fixed order. A session with no main request has no
/// entry.
pub(super) fn main_sessions(records: &Records) -> BTreeMap<&str, Vec<&Request>> {
    let mut sessions: BTreeMap<&str, Vec<&Request>> = BTreeMap::new();
    for request in records.requests().filter(|r| !r.subagent) {
        sessions.entry(&request.session).or_default().push(request);
    }
    for main in sessions.values_mut() {
        main.sort_by(|a, b| order(a).cmp(&order(b)));
    }
    sessions
}

/// True if `current` is a reset: its prompt is below 50% of the prompt of `previous`.
pub(super) fn is_reset(previous: &Request, current: &Request) -> bool {
    current.tokens.prompt().saturating_mul(2) < previous.tokens.prompt()
}

/// The prices of the request. `None` if the model has no price.
pub(super) fn price_of(prices: &Prices, request: &Request) -> Option<Price> {
    let price = prices.lookup(&request.model, request.seller)?;
    Some(
        price
            .at_time(request.ts_ms)
            .for_prompt(request.tokens.prompt()),
    )
}

/// The mix of the 5 minute and the 1 hour write price, by `share_1h` (from 0 to 1).
pub(super) fn write_price(price: &Price, share_1h: f64) -> f64 {
    price.cache_write * (1.0 - share_1h) + price.input * WRITE_1H_FACTOR * share_1h
}

/// The share of 1 hour write tokens in the write tokens of `requests`.
pub(super) fn share_1h(requests: &[&Request]) -> f64 {
    let (five, hour) = requests.iter().fold((0.0, 0.0), |(five, hour), r| {
        (five + r.tokens.0[1] as f64, hour + r.tokens.0[2] as f64)
    });
    if five + hour > 0.0 {
        hour / (five + hour)
    } else {
        0.0
    }
}

/// For each index, the index of the first reset after it, or the length of the list.
fn next_resets(requests: &[&Request]) -> Vec<usize> {
    let mut next = vec![requests.len(); requests.len()];
    for i in (0..requests.len().saturating_sub(1)).rev() {
        next[i] = if is_reset(requests[i], requests[i + 1]) {
            i + 1
        } else {
            next[i + 1]
        };
    }
    next
}

/// The group name of a tool name.
fn group_name(name: &str) -> &str {
    if BUILT_IN.contains(&name) {
        return name;
    }
    if name.starts_with(MCP_PREFIX) {
        return MCP_GROUP;
    }
    OTHER_GROUP
}

#[derive(Default)]
struct Sum {
    calls: u64,
    tokens: u64,
    usd: f64,
    remaining: u64,
}

/// A result of a session: time, characters, call id, group name, program of a `Bash` call.
type Item<'a> = (u64, u64, &'a str, &'a str, Option<&'a str>);

/// The results of the main lines, by session.
fn results_by_session(records: &Records) -> BTreeMap<&str, Vec<Item<'_>>> {
    let mut results: BTreeMap<&str, Vec<Item>> = BTreeMap::new();
    for (id, result) in records.tool_results.iter().filter(|(_, r)| !r.subagent) {
        let call = records.tool_uses.get(id);
        let name = call.map_or("", |c| c.name.as_str());
        let program = call.and_then(|c| c.program.as_deref());
        let item = (
            result.ts_ms,
            result.chars,
            id.as_str(),
            group_name(name),
            program,
        );
        results.entry(&result.session).or_default().push(item);
    }
    results
}

/// The carry cost of `records`. `None` if no result has a cost. `total_cost_usd` is the total
/// cost of the run.
pub(super) fn of_records(records: &Records, prices: &Prices, total_cost_usd: f64) -> Option<Carry> {
    let sessions = main_sessions(records);
    let mut groups: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut programs = ProgramSums::default();
    let mut unpriced = 0;
    for (session, mut list) in results_by_session(records) {
        let Some(main) = sessions.get(session) else {
            continue;
        };
        // The id makes the order total, so the sum of floats is the same in each run.
        list.sort_unstable();
        let (next, mix) = (next_resets(main), share_1h(main));
        for (ts_ms, chars, _, group, program) in list {
            let tokens = chars / CHARS_PER_TOKEN;
            let entry = main.partition_point(|r| r.ts_ms <= ts_ms);
            let Some(request) = main.get(entry).filter(|_| tokens > 0) else {
                continue;
            };
            if entry > 0 && is_reset(main[entry - 1], request) {
                continue;
            }
            let Some(price) = price_of(prices, request) else {
                unpriced += 1;
                continue;
            };
            let remaining = (next[entry] - entry - 1) as u64;
            let per_million = write_price(&price, mix) + remaining as f64 * price.cache_read;
            let usd = tokens as f64 * per_million / 1_000_000.0;
            if group == BASH_GROUP {
                programs.add(program, tokens, usd);
            }
            let sum = groups.entry(group).or_default();
            sum.calls += 1;
            sum.tokens += tokens;
            sum.usd += usd;
            sum.remaining += remaining;
        }
    }
    if groups.is_empty() {
        return None;
    }
    let total_usd: f64 = groups.values().map(|s| s.usd).sum();
    let mut rows: Vec<CarryRow> = groups
        .into_iter()
        .map(|(name, s)| CarryRow {
            name: name.to_owned(),
            calls: s.calls,
            result_tokens: s.tokens,
            carry_cost_usd: s.usd,
            share: if total_usd > 0.0 {
                s.usd / total_usd
            } else {
                0.0
            },
            mean_remaining_requests: s.remaining as f64 / s.calls as f64,
        })
        .collect();
    rows.sort_by(|a, b| {
        (b.carry_cost_usd.total_cmp(&a.carry_cost_usd))
            .then(b.result_tokens.cmp(&a.result_tokens))
            .then(a.name.cmp(&b.name))
    });
    rows.truncate(TOP_ROWS);
    Some(Carry {
        rows,
        total_usd,
        share_of_cost: (total_cost_usd > 0.0).then(|| total_usd / total_cost_usd),
        unpriced_results: unpriced,
        note: NOTE,
        bash_programs: programs.finish(),
    })
}

/// The carry block of the text report.
pub(super) fn section(out: &mut String, carry: Option<&Carry>) {
    let Some(c) = carry else {
        return;
    };
    let _ = writeln!(out, "\ncarry cost of tool results (estimate):");
    for row in &c.rows {
        let _ = writeln!(
            out,
            "{:<10}{:>8} calls{:>12} tokens{:>12}{:>7.1}%  {:.1} requests carried",
            row.name,
            row.calls,
            row.result_tokens,
            money(Some(row.carry_cost_usd)),
            100.0 * row.share,
            row.mean_remaining_requests
        );
    }
    let _ = write!(out, "total: {}", money(Some(c.total_usd)));
    if let Some(share) = c.share_of_cost {
        let _ = write!(out, " ({:.1}% of the total cost)", 100.0 * share);
    }
    let _ = writeln!(out, ", results without price: {}", c.unpriced_results);
    let _ = writeln!(out, "{}", c.note);
    bash::section(out, c.bash_programs.as_ref());
}

#[cfg(test)]
mod tests;
