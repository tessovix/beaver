//! The main request of one Claude Code log line, for the context notice.

use super::parse::{Body, parse_line};
use super::summary::WRITE_1H_FACTOR;
use super::tasks::effort::Effort;
use crate::price::Price;

/// How long the prompt cache of a request lives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CacheTtl {
    /// 5 minutes. Also the value when the log does not say.
    #[default]
    FiveMinutes,
    /// 1 hour.
    OneHour,
}

impl CacheTtl {
    /// The lifetime in milliseconds.
    pub fn ms(self) -> u64 {
        match self {
            Self::FiveMinutes => 5 * 60_000,
            Self::OneHour => 60 * 60_000,
        }
    }

    /// The USD per million tokens of a cache write with this lifetime.
    pub fn write_price(self, price: &Price) -> f64 {
        match self {
            Self::FiveMinutes => price.cache_write,
            Self::OneHour => price.input * WRITE_1H_FACTOR,
        }
    }
}

/// A request of the main chat of Claude Code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainRequest {
    /// The time of the line, in Unix milliseconds.
    pub ts_ms: u64,
    /// The model name.
    pub model: String,
    /// New input, cache read, and cache write tokens.
    pub prompt_tokens: u64,
    /// The reasoning effort of the line. `None`: no known level.
    pub effort: Option<Effort>,
    /// The lifetime of the cache that the request wrote. `None`: the request wrote no cache.
    pub cache_ttl: Option<CacheTtl>,
}

/// The main request of one JSONL line. `None` if the line has no usage, comes from a subagent, or
/// is not valid. It uses the parser of the meter.
pub fn main_request(line: &[u8]) -> Option<MainRequest> {
    let entry = parse_line(line, false).ok()??;
    let Body::Assistant {
        request: Some((_, request)),
        ..
    } = entry.body
    else {
        return None;
    };
    (!request.subagent).then(|| MainRequest {
        ts_ms: entry.ts_ms,
        model: request.model,
        prompt_tokens: request.tokens.prompt(),
        effort: request.effort,
        cache_ttl: if request.tokens.0[2] > 0 {
            Some(CacheTtl::OneHour)
        } else if request.tokens.0[1] > 0 {
            Some(CacheTtl::FiveMinutes)
        } else {
            None
        },
    })
}
