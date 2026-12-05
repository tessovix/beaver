//! The cost breakdown: parts of the cost that a transcript shows, from the logs of Claude Code.
//!
//! The parts overlap, for example a large read can be a repeated read. Do not add them. The
//! output holds counts, tokens, and costs only: no path, no hash of a path, and no content.

use serde::Serialize;

use super::collect::Records;
use super::tasks::TaskRow;
use crate::price::Prices;

mod render;
mod walk;

#[cfg(test)]
mod tests;

pub use render::{to_json, to_text};

/// The turn lengths: the label and the most requests of the bucket.
const TURN_BUCKETS: [(&str, u64); 5] = [
    ("1 request", 1),
    ("2 to 5 requests", 5),
    ("6 to 20 requests", 20),
    ("21 to 50 requests", 50),
    ("51 requests or more", u64::MAX),
];
const NOTE: &str = "The costs are estimates at list price: the tokens of a part, one cache write, \
     and one cache read for each later request before the next compaction. The parts overlap: \
     do not add them. Token counts of tool results are estimates.";
const NOT_AVAILABLE_NOTE: &str = "The logs of this agent do not give the other parts yet.";

/// Content of a kind, such as the large reads.
#[derive(Debug, Default)]
struct Part {
    count: u64,
    /// Estimated tokens of all of them.
    tokens: u64,
    /// Estimated USD.
    cost: f64,
}

/// A part with its cost.
#[derive(Debug, Serialize)]
pub(super) struct ContentRow {
    pub(super) count: u64,
    pub(super) tokens: u64,
    /// `None` if no request has a price.
    pub(super) cost_usd: Option<f64>,
}

#[derive(Debug, Serialize)]
pub(super) struct MediaRow {
    pub(super) images: u64,
    pub(super) documents: u64,
    pub(super) tokens: u64,
    pub(super) cost_usd: Option<f64>,
}

/// Requests after the third failed result in a row, or a later one.
#[derive(Debug, Serialize)]
pub(super) struct LoopRow {
    pub(super) requests: u64,
    /// The cost of these requests, all token types.
    pub(super) cost_usd: Option<f64>,
}

#[derive(Debug, Serialize)]
pub(super) struct TurnRow {
    pub(super) length: &'static str,
    pub(super) turns: u64,
    pub(super) requests: u64,
    pub(super) cost_usd: Option<f64>,
}

#[derive(Debug, Serialize)]
pub(super) struct CompactionRow {
    pub(super) count: u64,
    /// Compactions whose log line has both token counts. The sums use only these.
    pub(super) measured: u64,
    pub(super) tokens_before: u64,
    pub(super) tokens_after: u64,
}

/// The estimate of the tokens of the results against the growth of the prompt.
#[derive(Debug, Serialize)]
pub(super) struct Check {
    /// Estimated growth divided by measured growth. 1.0 is a perfect estimate.
    pub(super) ratio: f64,
    /// Pairs of requests that the ratio uses.
    pub(super) pairs: u64,
}

/// The parts that only the Claude Code logs give.
#[derive(Debug, Serialize)]
pub(super) struct Detail {
    pub(super) large_reads: ContentRow,
    pub(super) repeated_reads: ContentRow,
    pub(super) images_and_documents: MediaRow,
    pub(super) failure_loop: LoopRow,
    pub(super) turns: Vec<TurnRow>,
    pub(super) compaction: CompactionRow,
    /// `None`: not checked. No pair of requests gave a measured growth.
    pub(super) estimate_check: Option<Check>,
    /// Task groups and rework signals. `None`: the run did not ask git for commits.
    pub(super) tasks: Option<TaskRow>,
}

/// The cost breakdown of one meter run.
#[derive(Debug, Serialize)]
pub struct Breakdown {
    pub(super) agent: &'static str,
    pub(super) user_prompts: u64,
    /// `None` if the logs do not record a failed tool call.
    pub(super) failure_loops: Option<u64>,
    /// `None`: not available for the logs of this agent.
    pub(super) detail: Option<Detail>,
    pub(super) entry_cap_reached: bool,
    pub(super) note: &'static str,
}

impl Breakdown {
    /// Adds the task groups. A breakdown with no detail takes none.
    pub(super) fn set_tasks(&mut self, tasks: TaskRow) {
        if let Some(detail) = self.detail.as_mut() {
            detail.tasks = Some(tasks);
        }
    }
}

/// A turn bucket while it grows.
#[derive(Debug, Default, Clone, Copy)]
struct Bucket {
    turns: u64,
    requests: u64,
    cost: f64,
    priced: bool,
}

/// The sums of all transcripts.
#[derive(Default)]
struct Tally {
    large: Part,
    repeated: Part,
    media: Part,
    images: u64,
    documents: u64,
    loop_requests: u64,
    loop_cost: f64,
    turns: [Bucket; TURN_BUCKETS.len()],
    compactions: u64,
    compactions_measured: u64,
    tokens_before: u64,
    tokens_after: u64,
    check_pairs: u64,
    check_estimated: u64,
    check_measured: u64,
    /// True if a request has a price.
    priced: bool,
}

/// The cost breakdown of `records`. Only a trace run of Claude Code logs has all the parts.
pub fn breakdown(records: &Records, prices: &Prices) -> Breakdown {
    let format = records.format;
    let has_events = records.trace.enabled && format.has_breakdown();
    Breakdown {
        agent: format.name(),
        user_prompts: records.prompts.values().sum(),
        failure_loops: format
            .records_tool_failures()
            .then_some(records.failure_loops),
        detail: has_events.then(|| detail(records, prices)),
        entry_cap_reached: records.cap_reached,
        note: if has_events { NOTE } else { NOT_AVAILABLE_NOTE },
    }
}

fn detail(records: &Records, prices: &Prices) -> Detail {
    let mut tally = Tally::default();
    for items in &records.trace.contexts {
        walk::walk(items, records, prices, &mut tally);
    }
    let cost = |usd: f64| tally.priced.then_some(usd.min(f64::MAX));
    let row = |part: &Part| ContentRow {
        count: part.count,
        tokens: part.tokens,
        cost_usd: cost(part.cost),
    };
    Detail {
        large_reads: row(&tally.large),
        repeated_reads: row(&tally.repeated),
        images_and_documents: MediaRow {
            images: tally.images,
            documents: tally.documents,
            tokens: tally.media.tokens,
            cost_usd: cost(tally.media.cost),
        },
        failure_loop: LoopRow {
            requests: tally.loop_requests,
            cost_usd: (tally.loop_requests == 0 || tally.priced).then_some(tally.loop_cost),
        },
        turns: TURN_BUCKETS
            .iter()
            .zip(&tally.turns)
            .map(|((length, _), bucket)| TurnRow {
                length,
                turns: bucket.turns,
                requests: bucket.requests,
                cost_usd: (bucket.turns == 0 || bucket.priced).then_some(bucket.cost),
            })
            .collect(),
        compaction: CompactionRow {
            count: tally.compactions,
            measured: tally.compactions_measured,
            tokens_before: tally.tokens_before,
            tokens_after: tally.tokens_after,
        },
        estimate_check: (tally.check_measured > 0).then(|| Check {
            ratio: tally.check_estimated as f64 / tally.check_measured as f64,
            pairs: tally.check_pairs,
        }),
        tasks: None,
    }
}
