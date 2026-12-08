//! Adds one parsed entry to the records: the filter, the copies, and the failure loops.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::{Collector, LOOP_FAILURES, ToolUse};
use crate::meter::parse::{Body, Entry, Prompt, Request, ToolResult};

/// The rank of one line of a request: the line with the lowest rank is the one that the meter
/// keeps. One request can occur on many lines, and in many files: a streamed message has a line
/// for each block, and a forked subagent or a resumed session copies the lines of the first
/// session. The key is a total order, so the order of the files cannot change the result:
/// 1. the most output tokens (a streamed line grows),
/// 2. a main line before a copy in a subagent file (the main line is the original),
/// 3. the earliest time (the request started then),
/// 4. the lower session id,
/// 5. the model and the token counts, larger counts first.
fn copy_rank(request: &Request) -> impl Ord + '_ {
    (
        Reverse(request.tokens.output()),
        request.subagent,
        request.ts_ms,
        &request.session,
        &request.model,
        Reverse(request.tokens.0),
    )
}

/// True if `map` can take `key`: the key is in it, or it is not full.
fn has_room<K, V>(map: &HashMap<K, V>, key: &K, cap: usize, cap_reached: &mut bool) -> bool
where
    K: std::hash::Hash + Eq,
{
    let room = map.len() < cap || map.contains_key(key);
    *cap_reached |= !room;
    room
}

impl Collector {
    /// Counts one entry, if the filter keeps it.
    pub(in crate::meter) fn add_entry(&mut self, mut entry: Entry) {
        let counted = self.filter.keeps(&entry);
        if counted && !self.records.trace.add(&mut entry, self.cap) {
            self.records.cap_reached = true;
        }
        for event in entry.listing.into_iter().filter(|_| counted) {
            let listings = &mut self.records.listings;
            listings.add(event, entry.ts_ms, &entry.session);
        }
        match entry.body {
            Body::Assistant { request, tool_uses } => {
                for (id, name, program) in tool_uses {
                    self.add_tool_use(id, name, program, counted);
                }
                if let Some((key, mut data)) = request.filter(|_| counted) {
                    data.ts_ms = entry.ts_ms;
                    if self.records.format.first_copy_wins() {
                        self.add_first_request(key, data);
                    } else {
                        self.add_request(key, data);
                    }
                }
            }
            Body::User { prompt, results } if counted => {
                for (id, mut result) in results {
                    result.ts_ms = entry.ts_ms;
                    result.session.clone_from(&entry.session);
                    self.add_tool_result(id, result);
                }
                if let Some(prompt) = prompt {
                    self.add_prompt(entry.session, prompt);
                }
            }
            Body::User { .. } => {}
            Body::TraceOnly | Body::ListingOnly => {}
            Body::Usage { request, quota } => {
                if let Some(quota) = quota {
                    self.records.quotas.add(entry.ts_ms, quota);
                }
                if let Some((key, mut data)) = request.filter(|_| counted) {
                    data.ts_ms = entry.ts_ms;
                    self.add_first_request(key, data);
                }
            }
        }
    }

    /// Keeps one line of a request. The order of the files and lines does not change the result:
    /// see [`copy_rank`].
    fn add_request(&mut self, key: (String, String), data: Request) {
        let records = &mut self.records;
        if !has_room(&records.requests, &key, self.cap, &mut records.cap_reached) {
            return;
        }
        let replaces = records
            .requests
            .get(&key)
            .is_none_or(|old| copy_rank(&data) < copy_rank(old));
        if replaces {
            records.requests.insert(key, data);
        }
    }

    /// Keeps the first line of a request. The later lines are copies.
    fn add_first_request(&mut self, key: (String, String), data: Request) {
        let records = &mut self.records;
        if has_room(&records.requests, &key, self.cap, &mut records.cap_reached) {
            records.requests.entry(key).or_insert(data);
        }
    }

    fn add_prompt(&mut self, session: String, prompt: Prompt) {
        if prompt.0.is_some_and(|id| !self.first_prompt(id)) {
            return;
        }
        let records = &mut self.records;
        if has_room(
            &records.prompts,
            &session,
            self.cap,
            &mut records.cap_reached,
        ) {
            *records.prompts.entry(session).or_default() += 1;
        }
    }

    /// True if no counted prompt has the id. A full set takes no new id.
    fn first_prompt(&mut self, id: String) -> bool {
        let records = &mut self.records;
        if records.prompt_ids.contains(&id) {
            return false;
        }
        let room = records.prompt_ids.len() < self.cap;
        records.cap_reached |= !room;
        room && records.prompt_ids.insert(id)
    }

    fn add_tool_use(&mut self, id: String, name: String, program: Option<String>, counted: bool) {
        let records = &mut self.records;
        if has_room(&records.tool_uses, &id, self.cap, &mut records.cap_reached) {
            let call = records.tool_uses.entry(id).or_insert(ToolUse {
                name,
                program,
                counted,
            });
            call.counted |= counted;
        }
    }

    /// Counts a new result and the failure loop that it can complete.
    fn add_tool_result(&mut self, id: String, result: ToolResult) {
        let records = &mut self.records;
        if records.tool_results.contains_key(&id)
            || !has_room(
                &records.tool_results,
                &id,
                self.cap,
                &mut records.cap_reached,
            )
        {
            return;
        }
        self.failures = if result.is_error {
            self.failures.saturating_add(1)
        } else {
            0
        };
        if self.failures == LOOP_FAILURES {
            records.failure_loops += 1;
        }
        records.tool_results.insert(id, result);
    }
}
