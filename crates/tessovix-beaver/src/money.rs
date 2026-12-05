//! The numbers of the Money view: what the user used, and what some sources saved. The sums are
//! pure: the caller gives the clock, the settings, and the lines of the files. No source gives a
//! total, and no source has a baseline: a value that Beaver cannot know is `None`.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::price::{Price, Prices};
use crate::profile::Script;
use crate::usage::Usage;

mod read;
mod report;
mod script;

pub use report::{Report, Saved, ScriptRow, Used};

#[cfg(test)]
mod tests;

pub use read::for_each_line;

/// Milliseconds in one day.
pub const DAY_MS: u64 = 86_400_000;
/// A month has this number of days in the subscription value.
const MONTH_DAYS: f64 = 30.0;
/// A request with this status or a higher one gave no answer.
const FIRST_ERROR_STATUS: u16 = 400;
/// The route of a request to the local model of the user.
const LOCAL_ROUTE: &str = "local";
/// The text for the source that does not exist.
const NO_SAVER: &str = "unknown. No saver exists.";

/// The fields of a profile row that the view reads.
#[derive(Deserialize)]
struct ProfileRow {
    ts: u64,
    model: String,
    status: u16,
    route: String,
    cost_usd: Option<f64>,
    uncached_cost_usd: Option<f64>,
    list_cost_usd: Option<f64>,
    input_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    cache_write_tokens: Option<u64>,
    output_tokens: Option<u64>,
    script: Option<Script>,
    script_chars: Option<u64>,
}

impl ProfileRow {
    fn usage(&self) -> Usage {
        Usage {
            input_tokens: self.input_tokens,
            cache_read_tokens: self.cache_read_tokens,
            cache_write_tokens: self.cache_write_tokens,
            output_tokens: self.output_tokens,
            error: None,
        }
    }

    fn is_good(&self) -> bool {
        self.status < FIRST_ERROR_STATUS
    }
}

/// The fields of a delegation call that the view reads. A pass or fail line has no `status`.
#[derive(Deserialize)]
struct CallRow {
    time_ms: u64,
    status: String,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cost_usd: Option<f64>,
}

/// Sum of a signed difference of a source of savings.
#[derive(Default)]
struct Diff {
    usd: f64,
    requests: u64,
}

impl Diff {
    fn add(&mut self, usd: f64) {
        self.usd += usd;
        self.requests += 1;
    }

    fn saved(&self, source: &'static str, note: &str) -> Saved {
        let known = self.requests > 0;
        Saved {
            source,
            usd: known.then_some(self.usd),
            requests: self.requests,
            note: if known {
                note.to_owned()
            } else {
                "unknown. No request has the numbers for it.".to_owned()
            },
        }
    }
}

/// Running sums of the lines of the files.
pub struct Tally<'a> {
    since_ms: u64,
    prices: &'a Prices,
    reference: Option<Price>,
    proxy: Used,
    delegation: Used,
    cache: Diff,
    cheaper: Diff,
    free: Diff,
    scripts: script::Classes,
}

impl<'a> Tally<'a> {
    /// A tally for the rows at `since_ms` or later. `reference` is the price of the reference
    /// model of the user.
    pub fn new(since_ms: u64, prices: &'a Prices, reference_model: Option<&str>) -> Self {
        Self {
            since_ms,
            prices,
            reference: reference_model.and_then(|model| prices.lookup(model, None)),
            proxy: Used::default(),
            delegation: Used::default(),
            cache: Diff::default(),
            cheaper: Diff::default(),
            free: Diff::default(),
            scripts: script::Classes::default(),
        }
    }

    /// Adds one line of `profile.jsonl`. A line that is not valid does not count.
    pub fn add_profile_line(&mut self, line: &[u8]) {
        let Ok(row) = serde_json::from_slice::<ProfileRow>(line) else {
            return;
        };
        if row.ts < self.since_ms {
            return;
        }
        let is_local = row.route == LOCAL_ROUTE;
        if !is_local {
            add_used(&mut self.proxy, row.cost_usd, row.is_good());
            self.proxy.failed += u64::from(!row.is_good());
            self.add_differences(&row);
        }
        if row.is_good() && row.cost_usd == Some(0.0) {
            self.add_free(&row.usage(), row.ts);
        }
        self.scripts.add(&row, self.prices);
    }

    fn add_differences(&mut self, row: &ProfileRow) {
        let Some(cost) = row.cost_usd else {
            return;
        };
        if let Some(uncached) = row.uncached_cost_usd {
            self.cache.add(uncached - cost);
        }
        if let Some(list) = row.list_cost_usd {
            self.cheaper.add(list - cost);
        }
    }

    /// A request that cost 0 is worth the price of the reference model.
    fn add_free(&mut self, usage: &Usage, ts_ms: u64) {
        if let Some(worth) = self.reference.and_then(|price| price.cost(usage, ts_ms)) {
            self.free.add(worth);
        }
    }

    /// Adds one line of `delegations.jsonl`. A line that is not a call does not count.
    pub fn add_delegation_line(&mut self, line: &[u8]) {
        let Ok(call) = serde_json::from_slice::<CallRow>(line) else {
            return;
        };
        if call.time_ms < self.since_ms {
            return;
        }
        add_used(&mut self.delegation, call.cost_usd, call.status == "ok");
        if call.status == "ok" && call.cost_usd == Some(0.0) {
            let usage = Usage {
                input_tokens: call.input_tokens,
                output_tokens: call.output_tokens,
                ..Usage::default()
            };
            self.add_free(&usage, call.time_ms);
        }
    }

    /// The report. `logs` is the list value of the agent logs and the requests with no price.
    pub fn finish(
        self,
        days: u32,
        logs: Option<(f64, u64)>,
        reference_model: Option<String>,
        monthly_fee_usd: Option<f64>,
    ) -> Report {
        let agent_logs = logs.map(|(cost_usd, unpriced_requests)| Used {
            requests: 0,
            cost_usd,
            unpriced_requests,
            failed: 0,
        });
        let (english, scripts) = self.scripts.rows();
        let free_note = match (&reference_model, self.reference) {
            (None, _) => "unknown. Select a reference model.".to_owned(),
            (Some(_), None) => "unknown. The reference model has no price.".to_owned(),
            (Some(_), Some(_)) => {
                "Requests with cost 0 at the price of the reference model.".to_owned()
            }
        };
        let free = if self.reference.is_some() {
            self.free.saved("free_and_local", &free_note)
        } else {
            Saved {
                source: "free_and_local",
                usd: None,
                requests: 0,
                note: free_note,
            }
        };
        let saved = vec![
            self.cache.saved(
                "prompt_cache",
                "Cost with no cache, minus the cost. A negative value means that the cache cost more.",
            ),
            free,
            self.cheaper.saved(
                "cheaper_provider",
                "Cost at the Claude or GPT list price, minus the cost.",
            ),
            subscription(days, agent_logs.as_ref(), monthly_fee_usd),
            Saved {
                source: "beaver_saver",
                usd: None,
                requests: 0,
                note: NO_SAVER.to_owned(),
            },
        ];
        Report {
            days,
            proxy: self.proxy,
            delegation: self.delegation,
            agent_logs,
            saved,
            english_tokens_per_char: english,
            scripts,
            reference_model,
            monthly_fee_usd,
        }
    }
}

fn add_used(used: &mut Used, cost: Option<f64>, is_good: bool) {
    used.requests += 1;
    match cost {
        Some(cost) => used.cost_usd += cost,
        None if is_good => used.unpriced_requests += 1,
        None => {}
    }
}

/// The list value of the logs minus the fee of the days of the period.
fn subscription(days: u32, logs: Option<&Used>, fee: Option<f64>) -> Saved {
    let value = logs
        .zip(fee)
        .map(|(logs, fee)| logs.cost_usd - fee * f64::from(days) / MONTH_DAYS);
    let note = match (logs, fee) {
        (None, _) => "unknown. Beaver cannot read the agent logs.",
        (_, None) => "unknown. Type the monthly fee.",
        _ => "List value of the agent logs, minus the fee for the days of the period.",
    };
    Saved {
        source: "subscription",
        usd: value,
        requests: 0,
        note: note.to_owned(),
    }
}

/// The classes of the script table, by name.
type ByScript<T> = BTreeMap<Script, T>;
