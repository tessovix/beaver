//! The `Bash` row of the carry cost, by program. The rows add up to the `Bash` row.
//!
//! The output holds program names only (see `program`), never a command or an argument.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use super::program::OTHER;
use crate::meter::render::money;
use crate::meter::startup::listings::with_commas;

/// A result with more tokens than this is a large result.
pub(super) const LARGE_RESULT_TOKENS: u64 = 2_000;
/// Most program rows before the `other` row.
const TOP_PROGRAMS: usize = 8;
/// Most program names that the sums keep. Other names go to `other`.
const MAX_PROGRAMS: usize = 200;
/// The fixed note.
const NOTE: &str = "A large result stays in each later request until a compact. To read a part \
     of a file, use a line range or a search with a limit. A cut that forces one more call can \
     cost more. Beaver does not change any file.";

/// The `Bash` results of one program.
#[derive(Debug, Serialize)]
pub(in crate::meter) struct ProgramRow {
    /// The program name, or `other`.
    pub(in crate::meter) name: String,
    pub(in crate::meter) calls: u64,
    /// ESTIMATE: characters of the results divided by 4.
    pub(in crate::meter) result_tokens: u64,
    /// Results with more than 2,000 tokens.
    pub(in crate::meter) large_results: u64,
    pub(in crate::meter) carry_cost_usd: f64,
}

/// The `Bash` row by program.
#[derive(Debug, Serialize)]
pub(in crate::meter) struct BashPrograms {
    /// The programs with the highest cost, then one `other` row with the rest.
    pub(in crate::meter) rows: Vec<ProgramRow>,
    pub(in crate::meter) note: &'static str,
}

#[derive(Default)]
struct Sum {
    calls: u64,
    tokens: u64,
    large: u64,
    usd: f64,
}

impl Sum {
    fn add(&mut self, other: &Sum) {
        self.calls += other.calls;
        self.tokens += other.tokens;
        self.large += other.large;
        self.usd += other.usd;
    }
}

/// The sums of the `Bash` results by program name.
#[derive(Default)]
pub(super) struct ProgramSums<'a>(BTreeMap<&'a str, Sum>);

impl<'a> ProgramSums<'a> {
    /// Adds one result. A call with no program, or a new name after the limit, goes to `other`.
    pub(super) fn add(&mut self, program: Option<&'a str>, tokens: u64, usd: f64) {
        let has_room = |name: &&str| self.0.contains_key(name) || self.0.len() < MAX_PROGRAMS;
        let name = program.filter(has_room).unwrap_or(OTHER);
        let sum = self.0.entry(name).or_default();
        sum.calls += 1;
        sum.tokens += tokens;
        sum.large += u64::from(tokens > LARGE_RESULT_TOKENS);
        sum.usd += usd;
    }

    /// The top rows and the `other` row. `None` if no result was added.
    pub(super) fn finish(mut self) -> Option<BashPrograms> {
        if self.0.is_empty() {
            return None;
        }
        let mut other = self.0.remove(OTHER).unwrap_or_default();
        let mut named: Vec<(&str, Sum)> = self.0.into_iter().collect();
        named.sort_by(|(a_name, a), (b_name, b)| {
            (b.usd.total_cmp(&a.usd))
                .then(b.tokens.cmp(&a.tokens))
                .then(a_name.cmp(b_name))
        });
        for (_, rest) in named.split_off(TOP_PROGRAMS.min(named.len())) {
            other.add(&rest);
        }
        if other.calls > 0 {
            named.push((OTHER, other));
        }
        let rows = named
            .into_iter()
            .map(|(name, s)| ProgramRow {
                name: name.to_owned(),
                calls: s.calls,
                result_tokens: s.tokens,
                large_results: s.large,
                carry_cost_usd: s.usd,
            })
            .collect();
        Some(BashPrograms { rows, note: NOTE })
    }
}

/// The block of the text report.
pub(super) fn section(out: &mut String, programs: Option<&BashPrograms>) {
    let Some(p) = programs else {
        return;
    };
    let _ = writeln!(out, "Bash by program (estimate):");
    let large = with_commas(LARGE_RESULT_TOKENS);
    for row in &p.rows {
        let _ = writeln!(
            out,
            "{:<14}{:>8} calls{:>14} tokens{:>8} results over {large} tokens{:>12}",
            row.name,
            with_commas(row.calls),
            with_commas(row.result_tokens),
            with_commas(row.large_results),
            money(Some(row.carry_cost_usd)),
        );
    }
    let _ = writeln!(out, "{}", p.note);
}
