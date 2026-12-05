//! The skills and agents that Claude Code lists in each request, and the ones with no use in
//! the meter period.
//!
//! Claude Code writes the lists as `attachment` lines: `skill_listing` and
//! `agent_listing_delta`. An initial list replaces the earlier list of its type. A later list of
//! the same session adds entries, and an agent list can remove entries. The newest initial list
//! (time, then session id) and its later lists give the result.
//!
//! The size of an entry is the characters of its line. Tokens are an ESTIMATE: characters / 4.
//! The output holds names, counts, and fixed text. It holds no description of an entry.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Serialize;

pub(in crate::meter) mod read;

/// Most names that each map of the lists keeps.
const MAX_NAMES: usize = 2000;
/// Longest name that the lists keep.
const MAX_NAME_CHARS: usize = 100;
/// Characters for each token in the estimate.
const CHARS_PER_TOKEN: u64 = 4;
/// Most unused names that the output shows for each group.
const MAX_SHOWN_NAMES: usize = 5;
/// The group of the names that have no plugin part.
const OWN_GROUP: &str = "own";

/// Advice that the logs prove: it holds no number.
const NOTE: &str = "Claude Code sends the skill list and the agent list in each request. To lower \
     the load, disable a plugin that you do not use (claude plugin disable NAME) or remove a \
     skill. Beaver does not change your files.";

/// The type of a list entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::meter) enum Kind {
    Skill,
    Agent,
}

/// One list line of the log.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::meter) struct Listing {
    /// True if the list replaces the earlier list of its type.
    pub(in crate::meter) initial: bool,
    /// (name, characters of its line).
    pub(in crate::meter) added: Vec<(String, u64)>,
    pub(in crate::meter) removed: Vec<String>,
    /// Agents that the user cannot remove.
    pub(in crate::meter) built_in: Vec<String>,
}

/// A fact about the lists that one log line gives.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::meter) enum Event {
    Listed(Kind, Listing),
    Used(Kind, String),
}

/// True if the name is safe to keep: not empty, not too long, no control character.
fn is_clean(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control)
}

/// Inserts `name` if it is clean and the set has room.
fn insert_bounded(set: &mut BTreeSet<String>, name: String) {
    if is_clean(&name) && (set.len() < MAX_NAMES || set.contains(&name)) {
        set.insert(name);
    }
}

/// The current list of one type.
#[derive(Debug, Default)]
struct Track {
    /// (time, session) of the initial list that the entries come from.
    stamp: Option<(u64, String)>,
    /// Characters of the line of each name.
    entries: BTreeMap<String, u64>,
    built_in: BTreeSet<String>,
}

impl Track {
    fn add(&mut self, listing: Listing, ts_ms: u64, session: &str) {
        let stamp = (ts_ms, session.to_owned());
        if listing.initial {
            if self.stamp.as_ref().is_some_and(|old| *old > stamp) {
                return;
            }
            *self = Self {
                stamp: Some(stamp),
                ..Self::default()
            };
        } else if self
            .stamp
            .as_ref()
            .is_none_or(|(old_ts, old_session)| old_session != session || *old_ts > ts_ms)
        {
            return;
        }
        for name in listing.removed {
            self.entries.remove(&name);
        }
        for name in listing.built_in {
            insert_bounded(&mut self.built_in, name);
        }
        for (name, chars) in listing.added {
            let has_room = self.entries.len() < MAX_NAMES || self.entries.contains_key(&name);
            if is_clean(&name) && has_room {
                self.entries.insert(name, chars);
            }
        }
    }

    /// (name, characters) of each entry that a user can remove.
    fn removable(&self) -> impl Iterator<Item = (&str, u64)> {
        let entries = self.entries.iter();
        let kept = entries.filter(|(name, _)| !self.built_in.contains(*name));
        kept.map(|(name, chars)| (name.as_str(), *chars))
    }
}

/// The lists and the uses that the meter collects. Each map has a limit.
#[derive(Debug, Default)]
pub(in crate::meter) struct Collected {
    skills: Track,
    agents: Track,
    used_skills: BTreeSet<String>,
    used_agents: BTreeSet<String>,
}

impl Collected {
    /// Adds the event of a counted line of `session` at `ts_ms`.
    pub(in crate::meter) fn add(&mut self, event: Event, ts_ms: u64, session: &str) {
        match event {
            Event::Listed(Kind::Skill, listing) => self.skills.add(listing, ts_ms, session),
            Event::Listed(Kind::Agent, listing) => self.agents.add(listing, ts_ms, session),
            Event::Used(Kind::Skill, name) => insert_bounded(&mut self.used_skills, name),
            Event::Used(Kind::Agent, name) => insert_bounded(&mut self.used_agents, name),
        }
    }
}

/// The numbers of one group: a plugin, or the own skills and agents.
#[derive(Debug, Default, Serialize)]
pub(in crate::meter) struct Group {
    pub(in crate::meter) name: String,
    pub(in crate::meter) skills: u64,
    pub(in crate::meter) skills_used: u64,
    pub(in crate::meter) agents: u64,
    pub(in crate::meter) agents_used: u64,
    pub(in crate::meter) unused: u64,
    /// ESTIMATE: characters / 4 of the unused lines.
    pub(in crate::meter) unused_tokens: u64,
    /// The largest unused names, at most 5.
    pub(in crate::meter) largest_unused: Vec<String>,
}

/// The skills and agents with no use in the period, and the advice.
#[derive(Debug, Serialize)]
pub(in crate::meter) struct UnusedListings {
    /// Sorted by unused tokens, the largest first.
    pub(in crate::meter) groups: Vec<Group>,
    /// ESTIMATE: unused tokens in each request.
    pub(in crate::meter) unused_tokens: u64,
    /// `unused_tokens` over the median first prompt. `None` without a startup block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::meter) share_of_median_first_prompt: Option<f64>,
    pub(in crate::meter) note: &'static str,
}

/// The numbers of each group, and (characters, name) of its unused entries.
type Tally<'a> = BTreeMap<&'a str, (Group, Vec<(u64, &'a str)>)>;

/// The group of a name: the part before the first `:`, or "own".
fn group_of(name: &str) -> &str {
    name.split_once(':').map_or(OWN_GROUP, |(group, _)| group)
}

/// Adds the entries of one type to `groups`. `unused` collects (characters, name) by group.
fn tally<'a>(track: &'a Track, used: &BTreeSet<String>, kind: Kind, groups: &mut Tally<'a>) {
    for (name, chars) in track.removable() {
        let (group, unused) = groups.entry(group_of(name)).or_default();
        let is_used = used.contains(name);
        let (listed, used_count) = match kind {
            Kind::Skill => (&mut group.skills, &mut group.skills_used),
            Kind::Agent => (&mut group.agents, &mut group.agents_used),
        };
        *listed += 1;
        if is_used {
            *used_count += 1;
            continue;
        }
        group.unused += 1;
        group.unused_tokens += chars.div_ceil(CHARS_PER_TOKEN);
        unused.push((chars, name));
    }
}

/// The unused entries of `collected` by group. `median_first_prompt` is the median startup
/// tokens. `None` if no entry is unused.
pub(in crate::meter) fn unused_listings(
    collected: &Collected,
    median_first_prompt: Option<u64>,
) -> Option<UnusedListings> {
    let mut groups = BTreeMap::new();
    tally(
        &collected.skills,
        &collected.used_skills,
        Kind::Skill,
        &mut groups,
    );
    tally(
        &collected.agents,
        &collected.used_agents,
        Kind::Agent,
        &mut groups,
    );
    let mut groups: Vec<Group> = groups
        .into_iter()
        .map(|(name, (mut group, mut unused))| {
            unused.sort_unstable_by(|a, b| b.cmp(a));
            group.name = name.to_owned();
            let largest = unused.into_iter().take(MAX_SHOWN_NAMES);
            group.largest_unused = largest.map(|(_, n)| n.to_owned()).collect();
            group
        })
        .collect();
    groups.sort_by_key(|g| Reverse(g.unused_tokens));
    let unused_tokens: u64 = groups.iter().map(|g| g.unused_tokens).sum();
    if groups.iter().all(|g| g.unused == 0) {
        return None;
    }
    Some(UnusedListings {
        groups,
        unused_tokens,
        share_of_median_first_prompt: median_first_prompt
            .filter(|median| *median > 0)
            .map(|median| unused_tokens as f64 / median as f64),
        note: NOTE,
    })
}

/// The number with a comma between each group of three digits.
pub(in crate::meter) fn with_commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The block of the text report.
pub(in crate::meter) fn section(out: &mut String, unused: Option<&UnusedListings>) {
    let Some(u) = unused else {
        return;
    };
    let _ = writeln!(
        out,
        "\nSkills and agents listed in each request but not used in this period (estimate):"
    );
    let width = u
        .groups
        .iter()
        .map(|g| g.name.chars().count())
        .max()
        .unwrap_or(0);
    for g in &u.groups {
        let skills = format!("skills {} (used {})", g.skills, g.skills_used);
        let agents = format!("agents {} (used {})", g.agents, g.agents_used);
        let tokens = with_commas(g.unused_tokens);
        let _ = writeln!(
            out,
            "{:<width$} {skills:<20} {agents:<20} unused ~{tokens} tokens",
            g.name
        );
        if !g.largest_unused.is_empty() {
            let _ = writeln!(out, "  largest unused: {}", g.largest_unused.join(", "));
        }
    }
    let _ = write!(
        out,
        "Total unused: ~{} tokens in each request",
        with_commas(u.unused_tokens)
    );
    match u.share_of_median_first_prompt {
        Some(share) => {
            let _ = writeln!(out, ", {:.0}% of the median first prompt.", 100.0 * share);
        }
        None => {
            let _ = writeln!(out, ".");
        }
    }
    let _ = writeln!(out, "{}", u.note);
}

#[cfg(test)]
mod tests;
