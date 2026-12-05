//! The walk over the events of one transcript.

use std::collections::{HashMap, HashSet};

use super::super::collect::{LOOP_FAILURES, Records};
use super::super::summary::{Cost, cost_of};
use super::super::trace::{Class, Item, Media, Target, text_tokens};
use super::{Part, TURN_BUCKETS, Tally};
use crate::price::Prices;

/// A read result of this many estimated tokens is a large read.
const LARGE_READ_TOKENS: u64 = 5_000;
const PER_MILLION: f64 = 1_000_000.0;

/// The kind of content that a part of the breakdown counts.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Large,
    Repeated,
    Media,
}

/// Content that the next request writes to the cache. Each later request of the transcript before
/// the next compaction reads it.
struct Content {
    kind: Kind,
    /// The number of the request that writes it.
    next: usize,
    tokens: u64,
}

/// The state of one transcript.
#[derive(Default)]
struct Walk<'a> {
    seen: HashSet<&'a (String, String)>,
    /// Cache write and read price, USD for 1M tokens, of each request. `None`: no price.
    units: Vec<Option<(f64, f64)>>,
    /// `prefix[n]`: the sum of the read prices of the first `n` requests.
    prefix: Vec<f64>,
    content: Vec<Content>,
    calls: HashMap<&'a str, (Class, Option<Target>)>,
    reads: HashSet<Target>,
    failures: u32,
    /// Requests and cost of the open turn, and whether a request of it has a price.
    turn: Option<(u64, f64, bool)>,
    /// Prompt and output tokens of the last request, if no prompt or compaction followed it.
    last: Option<(u64, u64)>,
    /// Estimated tokens of the results since the last request.
    added: u64,
}

/// Adds the events of one transcript to the tally.
pub(super) fn walk(items: &[Item], records: &Records, prices: &Prices, tally: &mut Tally) {
    let mut walk = Walk {
        prefix: vec![0.0],
        ..Walk::default()
    };
    for item in items {
        match item {
            Item::Prompt { media, .. } => walk.prompt(*media, tally),
            Item::Request(key) => walk.request(key, records, prices, tally),
            Item::Call {
                id, class, target, ..
            } => walk.call(id, *class, *target),
            Item::Result {
                id,
                failed,
                chars,
                media,
            } => walk.result(id, *failed, text_tokens(*chars), *media, tally),
            Item::Compaction { before, after } => walk.compaction(*before, *after, tally),
        }
    }
    walk.flush(tally);
    walk.close_turn(tally);
}

impl<'a> Walk<'a> {
    fn prompt(&mut self, media: Media, tally: &mut Tally) {
        self.close_turn(tally);
        self.turn = Some((0, 0.0, false));
        self.last = None;
        self.add_media(media, tally);
    }

    fn request(
        &mut self,
        key: &'a (String, String),
        records: &Records,
        prices: &Prices,
        tally: &mut Tally,
    ) {
        let Some(request) = records.request(key).filter(|_| self.seen.insert(key)) else {
            return;
        };
        let unit = prices
            .lookup(&request.model, request.seller)
            .map(|p| p.at_time(request.ts_ms).for_prompt(request.tokens.prompt()))
            .map(|p| (p.cache_write, p.cache_read));
        tally.priced |= unit.is_some();
        self.units.push(unit);
        let reads = self.prefix.last().copied().unwrap_or(0.0);
        self.prefix.push(reads + unit.map_or(0.0, |(_, read)| read));
        let cost = cost_of(prices, request).map(Cost::total);
        if self.failures >= LOOP_FAILURES {
            tally.loop_requests += 1;
            tally.loop_cost += cost.unwrap_or(0.0);
        }
        if let Some((requests, sum, priced)) = self.turn.as_mut() {
            *requests += 1;
            *sum += cost.unwrap_or(0.0);
            *priced |= cost.is_some();
        }
        let prompt = request.tokens.prompt();
        if let Some((last_prompt, last_output)) =
            self.last.replace((prompt, request.tokens.output()))
            && prompt > last_prompt
        {
            tally.check_pairs += 1;
            tally.check_measured += prompt - last_prompt;
            tally.check_estimated += last_output + self.added;
        }
        self.added = 0;
    }

    fn call(&mut self, id: &'a str, class: Class, target: Option<Target>) {
        self.calls.insert(id, (class, target));
        if let (Class::Edit, Some(edit)) = (class, target) {
            self.reads.retain(|read| read.file != edit.file);
        }
    }

    fn result(&mut self, id: &str, failed: bool, text: u64, media: Media, tally: &mut Tally) {
        self.failures = if failed {
            self.failures.saturating_add(1)
        } else {
            0
        };
        let tokens = text.saturating_add(media.tokens);
        self.added = self.added.saturating_add(tokens);
        self.add_media(media, tally);
        let call = self.calls.get(id).copied();
        let Some((Class::Read, target)) = call.filter(|_| !failed) else {
            return;
        };
        if tokens >= LARGE_READ_TOKENS {
            self.add(Kind::Large, tokens, tally);
        }
        if let Some(target) = target
            && !self.reads.insert(target)
        {
            self.add(Kind::Repeated, tokens, tally);
        }
    }

    fn compaction(&mut self, before: Option<u64>, after: Option<u64>, tally: &mut Tally) {
        self.flush(tally);
        self.reads.clear();
        self.last = None;
        self.added = 0;
        tally.compactions += 1;
        if let (Some(before), Some(after)) = (before, after) {
            tally.compactions_measured += 1;
            tally.tokens_before = tally.tokens_before.saturating_add(before);
            tally.tokens_after = tally.tokens_after.saturating_add(after);
        }
    }

    fn add_media(&mut self, media: Media, tally: &mut Tally) {
        if media.is_empty() {
            return;
        }
        tally.images += u64::from(media.images);
        tally.documents += u64::from(media.documents);
        self.add(Kind::Media, media.tokens, tally);
    }

    /// Counts content now. Its cost needs the later requests, so `flush` adds it.
    fn add(&mut self, kind: Kind, tokens: u64, tally: &mut Tally) {
        tally.part(kind).add(tokens);
        let next = self.units.len();
        self.content.push(Content { kind, next, tokens });
    }

    /// Adds the cost of the content up to the end of a compaction segment or of the transcript.
    fn flush(&mut self, tally: &mut Tally) {
        let end = self.units.len();
        for content in self.content.drain(..) {
            let Some(write) = self.units.get(content.next) else {
                continue;
            };
            let write = write.map_or(0.0, |(write, _)| write);
            let read = self.prefix[end] - self.prefix[content.next + 1];
            tally.part(content.kind).cost += content.tokens as f64 * (write + read) / PER_MILLION;
        }
    }

    fn close_turn(&mut self, tally: &mut Tally) {
        let Some((requests, cost, priced)) = self.turn.take().filter(|(n, ..)| *n > 0) else {
            return;
        };
        let index = TURN_BUCKETS
            .iter()
            .position(|(_, most)| requests <= *most)
            .unwrap_or(TURN_BUCKETS.len() - 1);
        let bucket = &mut tally.turns[index];
        bucket.turns += 1;
        bucket.requests += requests;
        bucket.cost += cost;
        bucket.priced |= priced;
    }
}

impl Part {
    fn add(&mut self, tokens: u64) {
        self.count += 1;
        self.tokens = self.tokens.saturating_add(tokens);
    }
}

impl Tally {
    fn part(&mut self, kind: Kind) -> &mut Part {
        match kind {
            Kind::Large => &mut self.large,
            Kind::Repeated => &mut self.repeated,
            Kind::Media => &mut self.media,
        }
    }
}
