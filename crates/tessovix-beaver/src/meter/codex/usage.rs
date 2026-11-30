//! The token counters of Codex, and the requests of the logs that have no usage records.

use serde_json::Value;

use super::super::parse::Tokens;

/// The names of the counters. The first four make the [`Tokens`].
const KEYS: [&str; 6] = [
    "input_tokens",
    "cached_input_tokens",
    "cache_write_input_tokens",
    "output_tokens",
    "reasoning_output_tokens",
    "total_tokens",
];
const COUNTED: usize = 4;

/// One usage object, in the order of [`KEYS`]. An absent counter is 0.
#[derive(Debug, Default, Clone, Copy)]
struct Usage([u64; 6]);

impl Usage {
    fn read(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        Some(Self(KEYS.map(|key| {
            object.get(key).and_then(Value::as_u64).unwrap_or(0)
        })))
    }

    /// The input of Codex includes the cached and the written tokens. The output includes the
    /// reasoning tokens.
    fn tokens(self) -> Tokens {
        let [input, cached, write, output, ..] = self.0;
        let new = input.saturating_sub(cached).saturating_sub(write);
        Tokens([new, write, 0, cached, output])
    }

    /// True if one of the counted values is lower than in `other`.
    fn lower_than(self, other: Self) -> bool {
        self.0
            .iter()
            .zip(other.0)
            .take(COUNTED)
            .any(|(a, b)| *a < b)
    }

    fn minus(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| {
            self.0[i].saturating_sub(other.0[i])
        }))
    }

    fn is_empty(self) -> bool {
        self.0.iter().take(COUNTED).all(|n| *n == 0)
    }
}

/// The tokens of the usage object of one request.
pub(super) fn tokens(usage: &Value) -> Option<Tokens> {
    Usage::read(usage).map(Usage::tokens)
}

/// What the earlier lines of a file say about the usage.
#[derive(Debug, Default)]
pub(super) struct History {
    /// The file has usage records, so its `token_count` events give no requests.
    has_records: bool,
    /// The total of the last `token_count` event.
    total: Usage,
}

impl History {
    pub(super) fn saw_record(&mut self) {
        self.has_records = true;
    }

    /// The key and the tokens of the request of a `token_count` event, if it counts. The key is
    /// the same for a copy of the event in a different file.
    pub(super) fn count(&mut self, info: &Value) -> Option<(String, Tokens)> {
        let total = info.get("total_token_usage").and_then(Usage::read)?;
        let last = info.get("last_token_usage").and_then(Usage::read);
        let last = last.unwrap_or_default();
        let previous = std::mem::replace(&mut self.total, total);
        if self.has_records {
            return None;
        }
        // A lower total shows that Codex started the total again.
        let used = if total.lower_than(previous) {
            last
        } else {
            total.minus(previous)
        };
        if used.is_empty() {
            return None;
        }
        Some((format!("{:?}{:?}", total.0, last.0), used.tokens()))
    }
}
