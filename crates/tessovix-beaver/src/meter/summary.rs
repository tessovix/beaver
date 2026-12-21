//! Records and prices to the numbers that the meter prints.

use std::collections::{BTreeMap, BTreeSet};

use super::carry;
use super::collect::Records;
use super::gaps;
use super::hours;
use super::parse::{Request, Tokens, UNKNOWN};
use super::rows::{Group, ModelRow, SessionRow, Summary, TokenType, ToolRow, Totals};
use super::shadow::{hint_for, subagent_shadow};
use super::startup;
use crate::price::{Price, Prices, Seller};

/// A 1 hour cache write costs this number of times the input price.
pub(super) const WRITE_1H_FACTOR: f64 = 2.0;
const TOP_SESSIONS: usize = 10;
const SESSION_ID_CHARS: usize = 8;
const CHARS_PER_TOKEN: u64 = 4;
/// The note for a model that a seller row names and that has no cost.
const SELLER_NOTE: &str = "No DeepSeek API seller is known for a DeepSeek model with no price. \
     You can set its price in prices.json.";

/// The cost of one request.
#[derive(Clone, Copy)]
pub(super) enum Cost {
    /// USD for each token type.
    ByType([f64; 5]),
    /// One USD value from the log.
    Recorded(f64),
}

impl Cost {
    /// USD of the request.
    pub(super) fn total(self) -> f64 {
        match self {
            Self::ByType(cost) => cost.iter().sum(),
            Self::Recorded(cost) => cost,
        }
    }
}

/// A Beaver price comes first. Else the cost in the log counts.
pub(super) fn cost_of(prices: &Prices, request: &Request) -> Option<Cost> {
    let Some(price) = prices.lookup(&request.model, request.seller) else {
        return request.recorded_cost.map(Cost::Recorded);
    };
    let price = price
        .at_time(request.ts_ms)
        .for_prompt(request.tokens.prompt());
    Some(Cost::ByType(cost_by_type(&price, request.tokens)))
}

/// Running sum of a group of requests.
#[derive(Default)]
struct Sum {
    requests: u64,
    priced: u64,
    tokens: Tokens,
    /// USD for each token type, from the Beaver prices.
    cost: [f64; 5],
    /// USD that the agent recorded, for requests with no Beaver price.
    recorded: f64,
}

impl Sum {
    fn add(&mut self, request: &Request, cost: Option<Cost>) {
        self.requests += 1;
        self.tokens.add(request.tokens);
        let Some(cost) = cost else {
            return;
        };
        self.priced += 1;
        match cost {
            Cost::ByType(cost) => {
                for (sum, c) in self.cost.iter_mut().zip(cost) {
                    *sum += c;
                }
            }
            Cost::Recorded(cost) => self.recorded += cost,
        }
    }

    /// USD of all requests that have a cost.
    fn total_usd(&self) -> f64 {
        self.cost.iter().sum::<f64>() + self.recorded
    }

    fn cost_usd(&self) -> Option<f64> {
        (self.priced > 0 || self.requests == 0).then(|| self.total_usd())
    }

    fn cache_hit_share(&self) -> f64 {
        let read = self.tokens.0[Tokens::CACHE_READ];
        share(read as f64, self.tokens.prompt() as f64)
    }

    fn group(&self) -> Group {
        Group {
            requests: self.requests,
            tokens: self.tokens.total(),
            cost_usd: self.cost_usd(),
            cache_hit_share: self.cache_hit_share(),
        }
    }
}

fn share(part: f64, whole: f64) -> f64 {
    if whole > 0.0 { part / whole } else { 0.0 }
}

/// USD of `tokens` for each token type.
pub(super) fn cost_by_type(price: &Price, tokens: Tokens) -> [f64; 5] {
    let per_million = [
        price.input,
        price.cache_write,
        price.input * WRITE_1H_FACTOR,
        price.cache_read,
        price.output,
    ];
    std::array::from_fn(|i| tokens.0[i] as f64 * per_million[i] / 1_000_000.0)
}

/// Computes the numbers of `records` with the list prices.
pub fn summarize(records: &Records, prices: &Prices) -> Summary {
    let mut all = Sum::default();
    let mut main = Sum::default();
    let mut subagents = Sum::default();
    let mut models: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut sessions: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut unpriced = BTreeSet::new();
    let mut seller_note = None;
    for request in records.requests() {
        let cost = cost_of(prices, request);
        if cost.is_none() {
            unpriced.insert(request.model.clone());
            if Seller::any_sells(&request.model.to_lowercase()) {
                seller_note = Some(SELLER_NOTE);
            }
        }
        let side = if request.subagent {
            &mut subagents
        } else {
            &mut main
        };
        for sum in [
            &mut all,
            side,
            models.entry(&request.model).or_default(),
            sessions.entry(&request.session).or_default(),
        ] {
            sum.add(request, cost);
        }
    }
    // A session with prompts and no request is also a session.
    for session in records.prompts.keys() {
        sessions.entry(session).or_default();
    }
    let count = |keep: fn(&Request) -> bool| records.requests().filter(|r| keep(r)).count() as u64;
    let format = records.format;
    let failures = format.records_tool_failures();
    let totals = Totals {
        sessions: sessions.len() as u64,
        requests: all.requests,
        user_prompts: records.prompts.values().sum(),
        cost_usd: all.total_usd(),
        unpriced_requests: all.requests - all.priced,
    };
    Summary {
        token_types: token_types(&all, format.token_types()),
        recorded_cost_usd: all.recorded,
        cache_hit_share: all.cache_hit_share(),
        models: model_rows(models),
        main: main.group(),
        subagents: subagents.group(),
        subagent_shadow: subagent_shadow(records, prices).map(|mut shadow| {
            shadow.hint = hint_for(shadow.difference_usd, totals.cost_usd);
            shadow
        }),
        top_sessions: top_sessions(sessions, records),
        tools: tool_rows(records),
        totals,
        failure_loops: failures.then_some(records.failure_loops),
        hook_denied_calls: records
            .tool_results
            .values()
            .filter(|r| r.hook_denied)
            .count() as u64,
        non_standard_speed_requests: count(|r| r.other_speed),
        multi_iteration_requests: count(|r| r.many_iterations),
        unpriced_models: unpriced.into_iter().collect(),
        seller_note,
        files_read: records.files_read,
        unreadable_files: records.unreadable_files,
        skipped_lines: records.skipped_lines,
        entry_cap_reached: records.cap_reached,
        compressed_files: records.compressed_files,
        quota: records.quotas.list(),
        hours: hours::of_records(records, prices)
            .iter()
            .map(|(start, rows)| hours::hour_row(*start, rows))
            .collect(),
        saved_only_requests: 0,
        history_note: None,
        startup: startup::of_records(records, prices, all.total_usd()),
        unused_mcp: None,
        unused_listings: None,
        carry: carry::of_records(records, prices, all.total_usd()),
        idle_gaps: gaps::of_records(records, prices, all.total_usd()),
        nudges: None,
        route_shadow: None,
        note: format.note(),
    }
}

/// One row for each token type that has a name in the format.
fn token_types(all: &Sum, names: [Option<&'static str>; 5]) -> Vec<TokenType> {
    let total_tokens = all.tokens.total() as f64;
    let total_cost: f64 = all.cost.iter().sum();
    names
        .into_iter()
        .zip(all.tokens.0.into_iter().zip(all.cost))
        .filter_map(|(name, (tokens, cost_usd))| {
            Some(TokenType {
                name: name?,
                tokens,
                token_share: share(tokens as f64, total_tokens),
                cost_usd,
                cost_share: share(cost_usd, total_cost),
            })
        })
        .collect()
}

/// Models, the highest cost first.
fn model_rows(models: BTreeMap<&str, Sum>) -> Vec<ModelRow> {
    let mut rows: Vec<ModelRow> = models
        .into_iter()
        .map(|(model, sum)| ModelRow {
            model: model.to_owned(),
            group: sum.group(),
        })
        .collect();
    rows.sort_by(|a, b| {
        let cost = |r: &ModelRow| r.group.cost_usd.unwrap_or(0.0);
        cost(b)
            .total_cmp(&cost(a))
            .then(b.group.tokens.cmp(&a.group.tokens))
    });
    rows
}

/// The sessions with the highest cost.
fn top_sessions(sessions: BTreeMap<&str, Sum>, records: &Records) -> Vec<SessionRow> {
    let mut all: Vec<(&str, Sum)> = sessions.into_iter().collect();
    all.sort_by(|(_, a), (_, b)| {
        b.total_usd()
            .total_cmp(&a.total_usd())
            .then(b.tokens.total().cmp(&a.tokens.total()))
    });
    all.into_iter()
        .take(TOP_SESSIONS)
        .map(|(id, sum)| SessionRow {
            session: records.format.short_session(id, SESSION_ID_CHARS),
            requests: sum.requests,
            prompts: records.prompts.get(id).copied().unwrap_or(0),
            cost_usd: sum.cost_usd(),
            cache_hit_share: sum.cache_hit_share(),
            mean_prompt_tokens: sum.tokens.prompt().checked_div(sum.requests).unwrap_or(0),
        })
        .collect()
}

/// Tools, the largest results first.
fn tool_rows(records: &Records) -> Vec<ToolRow> {
    let mut tools: BTreeMap<&str, ToolRow> = BTreeMap::new();
    for call in records.tool_uses.values().filter(|c| c.counted) {
        tools.entry(&call.name).or_default().calls += 1;
    }
    // `est_result_tokens` holds characters until the loop ends.
    for (id, result) in &records.tool_results {
        let name = records
            .tool_uses
            .get(id)
            .map_or(UNKNOWN, |c| c.name.as_str());
        let row = tools.entry(name).or_default();
        *row.errors.get_or_insert(0) += u64::from(result.is_error && !result.hook_denied);
        row.hook_denied += u64::from(result.hook_denied);
        row.est_result_tokens = row.est_result_tokens.saturating_add(result.chars);
    }
    let failures = records.format.records_tool_failures();
    let mut rows: Vec<ToolRow> = tools
        .into_iter()
        .map(|(name, row)| ToolRow {
            name: name.to_owned(),
            errors: failures.then(|| row.errors.unwrap_or(0)),
            est_result_tokens: row.est_result_tokens / CHARS_PER_TOKEN,
            ..row
        })
        .collect();
    rows.sort_by(|a, b| {
        b.est_result_tokens
            .cmp(&a.est_result_tokens)
            .then(b.calls.cmp(&a.calls))
    });
    rows
}
