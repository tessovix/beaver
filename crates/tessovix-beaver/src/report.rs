//! `beaver report`: local statistics computed from the profile JSONL.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::BufRead;

use crate::profile::{CallType, Row};

/// Whether a request could run on a local model with `max_context` tokens of context.
///
/// Image-free and fitting in context. Tool use does not matter on its own.
pub fn local_eligible(row: &Row, max_context: u64) -> bool {
    !row.has_image && row.est_input_tokens <= max_context
}

/// Count and cost of a group of rows.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Group {
    pub requests: u64,
    pub cost: f64,
}

impl Group {
    fn add(&mut self, row: &Row) {
        self.requests += 1;
        self.cost += row.cost_usd.unwrap_or(0.0);
    }
}

/// Aggregated profile.
#[derive(Debug, Default)]
pub struct Report {
    pub rows: u64,
    pub bad_lines: u64,
    pub by_agent: BTreeMap<String, Group>,
    pub auxiliary: Group,
    pub main: Group,
    pub eligible_requests: u64,
    pub tokens: u64,
    pub eligible_tokens: u64,
    pub cost: f64,
    pub eligible_cost: f64,
    pub input: u64,
    pub cache_read: u64,
    est_tokens: Vec<u64>,
}

fn row_tokens(r: &Row) -> u64 {
    [
        r.input_tokens,
        r.cache_read_tokens,
        r.cache_write_tokens,
        r.output_tokens,
    ]
    .iter()
    .map(|t| t.unwrap_or(0))
    .sum()
}

impl Report {
    /// Adds one row.
    pub fn add(&mut self, row: &Row, max_context: u64) {
        self.rows += 1;
        self.by_agent.entry(row.agent.clone()).or_default().add(row);
        match row.call_type {
            CallType::Auxiliary => self.auxiliary.add(row),
            CallType::Main => self.main.add(row),
        }
        let (tokens, cost) = (row_tokens(row), row.cost_usd.unwrap_or(0.0));
        self.tokens += tokens;
        self.cost += cost;
        if local_eligible(row, max_context) {
            self.eligible_requests += 1;
            self.eligible_tokens += tokens;
            self.eligible_cost += cost;
        }
        self.input += [
            row.input_tokens,
            row.cache_read_tokens,
            row.cache_write_tokens,
        ]
        .iter()
        .map(|t| t.unwrap_or(0))
        .sum::<u64>();
        self.cache_read += row.cache_read_tokens.unwrap_or(0);
        self.est_tokens.push(row.est_input_tokens);
    }

    /// Reads JSONL lines; unparsable lines are counted, not fatal.
    pub fn from_reader(reader: impl BufRead, max_context: u64) -> std::io::Result<Self> {
        let mut rep = Self::default();
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Row>(&line) {
                Ok(row) => rep.add(&row, max_context),
                Err(_) => rep.bad_lines += 1,
            }
        }
        Ok(rep)
    }

    /// Nearest-rank percentile (`p` in 1..=100) of `est_input_tokens`.
    pub fn percentile(&self, p: usize) -> Option<u64> {
        if self.est_tokens.is_empty() {
            return None;
        }
        let mut v = self.est_tokens.clone();
        v.sort_unstable();
        let rank = (p * v.len()).div_ceil(100).max(1);
        v.get(rank - 1).copied()
    }

    /// Plain-text report.
    pub fn render(&self, max_context: u64) -> String {
        let pct = |a: f64, b: f64| if b > 0.0 { 100.0 * a / b } else { 0.0 };
        let mut s = String::new();
        let _ = writeln!(
            s,
            "rows: {} (bad lines skipped: {})",
            self.rows, self.bad_lines
        );
        let _ = writeln!(s, "\nby agent:");
        for (k, g) in &self.by_agent {
            let _ = writeln!(s, "  {k:<12} {:>7} requests  ${:.4}", g.requests, g.cost);
        }
        let _ = writeln!(s, "\nby call type:");
        for (k, g) in [("auxiliary", &self.auxiliary), ("main", &self.main)] {
            let _ = writeln!(
                s,
                "  {k:<12} {:>7} requests  ${:.4}  ({:.1}% of cost)",
                g.requests,
                g.cost,
                pct(g.cost, self.cost)
            );
        }
        let _ = writeln!(
            s,
            "\nlocal-eligible (no image, est input <= {max_context} tokens):"
        );
        let _ = writeln!(
            s,
            "  requests {:.1}%  tokens {:.1}%  cost {:.1}%",
            pct(self.eligible_requests as f64, self.rows as f64),
            pct(self.eligible_tokens as f64, self.tokens as f64),
            pct(self.eligible_cost, self.cost),
        );
        let _ = writeln!(s, "\nest input tokens per request:");
        let [p50, p90, p99] = [50, 90, 99].map(|p| self.percentile(p));
        let show = |v: Option<u64>| v.map_or("-".to_owned(), |n| n.to_string());
        let _ = writeln!(
            s,
            "  p50 {}  p90 {}  p99 {}",
            show(p50),
            show(p90),
            show(p99)
        );
        let _ = writeln!(
            s,
            "\ncache-read share of input tokens: {:.1}%",
            pct(self.cache_read as f64, self.input as f64)
        );
        let _ = writeln!(s, "total cost: ${:.4}", self.cost);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Api;

    fn row(est: u64, call: CallType, image: bool, cost: f64, tokens: u64) -> Row {
        Row {
            ts: 0,
            api: Api::OpenaiChat,
            agent: "opencode".into(),
            model: "m".into(),
            stream: false,
            est_input_tokens: est,
            system_chars: 0,
            message_count: 1,
            user_turns: 1,
            tool_count: 0,
            tool_result_count: 0,
            has_image: image,
            max_tokens: None,
            call_type: call,
            project: None,
            session: "s".into(),
            turn_index: 1,
            first_in_session: true,
            status: 200,
            error: None,
            ttft_ms: Some(1),
            duration_ms: 2,
            aborted: false,
            input_tokens: Some(tokens),
            cache_read_tokens: None,
            cache_write_tokens: None,
            output_tokens: None,
            cost_usd: Some(cost),
            route: "frontier".into(),
            route_reason: "passthrough".into(),
            uncached_cost_usd: None,
            list_cost_usd: None,
            script: None,
            script_chars: None,
        }
    }

    #[test]
    fn eligibility_edges() {
        assert!(local_eligible(
            &row(32_000, CallType::Main, false, 0.0, 0),
            32_000
        ));
        assert!(!local_eligible(
            &row(32_001, CallType::Auxiliary, false, 0.0, 0),
            32_000
        ));
        assert!(!local_eligible(
            &row(10, CallType::Auxiliary, true, 0.0, 0),
            32_000
        ));
        let mut tools = row(10, CallType::Main, false, 0.0, 0);
        tools.tool_count = 5;
        assert!(local_eligible(&tools, 32_000));
    }

    #[test]
    fn percentages_on_fixture_and_bad_lines() {
        let rows = [
            row(100, CallType::Auxiliary, false, 1.0, 100),
            row(40_000, CallType::Main, false, 3.0, 300),
            row(200, CallType::Main, true, 1.0, 100),
            row(300, CallType::Main, false, 5.0, 500),
        ];
        let mut text: String = rows
            .iter()
            .map(|r| serde_json::to_string(r).unwrap() + "\n")
            .collect();
        text.push_str("garbage\n\n{\"half\":1}\n");
        let rep = Report::from_reader(text.as_bytes(), 32_000).unwrap();
        assert_eq!((rep.rows, rep.bad_lines), (4, 2));
        assert_eq!(rep.eligible_requests, 2);
        assert_eq!(rep.eligible_tokens, 600);
        assert!((rep.eligible_cost - 6.0).abs() < 1e-9);
        assert!((rep.auxiliary.cost - 1.0).abs() < 1e-9);
        assert!((rep.main.cost - 9.0).abs() < 1e-9);
        assert_eq!(rep.percentile(50), Some(200));
        assert_eq!(rep.percentile(99), Some(40_000));
        let out = rep.render(32_000);
        assert!(
            out.contains("requests 50.0%  tokens 60.0%  cost 60.0%"),
            "{out}"
        );
        assert!(out.contains("opencode"));
    }

    #[test]
    fn empty_input_renders() {
        let rep = Report::from_reader("".as_bytes(), 32_000).unwrap();
        assert_eq!(rep.percentile(50), None);
        assert!(rep.render(32_000).contains("rows: 0"));
    }
}
