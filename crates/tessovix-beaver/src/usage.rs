//! Token usage and error type read from upstream responses (SSE stream or plain JSON).

use serde_json::Value;

/// Cap on buffered non-SSE bodies and on a single unterminated SSE line.
const MAX_BUFFER: usize = 8 * 1024 * 1024;

/// Usage normalised so `input_tokens` excludes cached tokens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Upstream `error.type`, if the response carried one.
    pub error: Option<String>,
}

impl Usage {
    /// Later non-`None` values replace earlier ones (Anthropic reports usage in two events).
    fn merge(&mut self, o: Self) {
        self.input_tokens = o.input_tokens.or(self.input_tokens);
        self.cache_read_tokens = o.cache_read_tokens.or(self.cache_read_tokens);
        self.cache_write_tokens = o.cache_write_tokens.or(self.cache_write_tokens);
        self.output_tokens = o.output_tokens.or(self.output_tokens);
        self.error = o.error.or(self.error.take());
    }
}

fn u64_at(v: &Value, key: &str) -> Option<u64> {
    v.get(key)?.as_u64()
}

/// Reads one `usage` object. OpenAI shapes (`prompt_tokens`, or `input_tokens_details`) include
/// cached tokens in the input count and are normalised; Anthropic's are already separate.
fn parse_usage_obj(u: &Value) -> Usage {
    let openai_details = u
        .get("prompt_tokens_details")
        .or_else(|| u.get("input_tokens_details"));
    let is_openai = u.get("prompt_tokens").is_some() || openai_details.is_some();
    let input = u64_at(u, "input_tokens").or_else(|| u64_at(u, "prompt_tokens"));
    let output = u64_at(u, "output_tokens").or_else(|| u64_at(u, "completion_tokens"));
    if is_openai {
        let cached = openai_details.and_then(|d| u64_at(d, "cached_tokens"));
        // `cached_tokens` excludes the written tokens. All writes get the price of a 30 minute
        // write: a 12 hour write costs more, so the cost can be low.
        let written = openai_details.and_then(|d| u64_at(d, "cache_write_tokens"));
        return Usage {
            input_tokens: input.map(|i| {
                i.saturating_sub(cached.unwrap_or(0))
                    .saturating_sub(written.unwrap_or(0))
            }),
            cache_read_tokens: cached,
            cache_write_tokens: written,
            output_tokens: output,
            error: None,
        };
    }
    Usage {
        input_tokens: input,
        cache_read_tokens: u64_at(u, "cache_read_input_tokens"),
        cache_write_tokens: u64_at(u, "cache_creation_input_tokens"),
        output_tokens: output,
        error: None,
    }
}

/// Extracts usage/error from one JSON document or SSE event payload of any of the 3 APIs.
pub fn parse_value(v: &Value) -> Usage {
    let mut out = Usage::default();
    let found = v
        .get("usage")
        .or_else(|| v.get("message").and_then(|m| m.get("usage")))
        .or_else(|| v.get("response").and_then(|r| r.get("usage")));
    if let Some(u) = found.filter(|u| u.is_object()) {
        out = parse_usage_obj(u);
    }
    out.error = v
        .get("error")
        .and_then(|e| e.get("type"))
        .and_then(Value::as_str)
        .map(sanitize_error);
    out
}

const ERROR_TYPE_MAX: usize = 64;

/// Keeps an upstream `error.type` only if it is 1-64 chars of `[a-z0-9_.-]`, else `"other"`.
fn sanitize_error(s: &str) -> String {
    let ok = !s.is_empty()
        && s.len() <= ERROR_TYPE_MAX
        && s.bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'));
    if ok { s } else { "other" }.to_owned()
}

/// Parses a complete non-stream JSON body; `Usage::default()` if it is not JSON.
pub fn parse_json_body(body: &[u8]) -> Usage {
    serde_json::from_slice(body)
        .map(|v: Value| parse_value(&v))
        .unwrap_or_default()
}

/// Incremental tap over a response body; feed chunks as they stream through.
#[derive(Debug)]
pub struct UsageTap {
    sse: bool,
    buf: Vec<u8>,
    usage: Usage,
}

impl UsageTap {
    /// `sse` selects line-based SSE parsing; otherwise the body is buffered and parsed at the end.
    pub fn new(sse: bool) -> Self {
        Self {
            sse,
            buf: Vec::new(),
            usage: Usage::default(),
        }
    }

    /// Feeds a chunk; chunk boundaries may fall anywhere.
    pub fn push(&mut self, chunk: &[u8]) {
        if !self.sse {
            if self.buf.len() + chunk.len() <= MAX_BUFFER {
                self.buf.extend_from_slice(chunk);
            }
            return;
        }
        self.buf.extend_from_slice(chunk);
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            self.line(&line);
        }
        if self.buf.len() > MAX_BUFFER {
            self.buf.clear();
        }
    }

    fn line(&mut self, line: &[u8]) {
        let line = line.trim_ascii();
        let Some(data) = line.strip_prefix(b"data:") else {
            return;
        };
        if let Ok(v) = serde_json::from_slice::<Value>(data.trim_ascii()) {
            self.usage.merge(parse_value(&v));
        }
    }

    /// Final usage; flushes an unterminated last line / the buffered JSON body.
    pub fn finish(mut self) -> Usage {
        if self.sse {
            let rest = std::mem::take(&mut self.buf);
            self.line(&rest);
        } else {
            let body = std::mem::take(&mut self.buf);
            self.usage = parse_json_body(&body);
        }
        self.usage
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(sse: &str, step: usize) -> Usage {
        let mut tap = UsageTap::new(true);
        for c in sse.as_bytes().chunks(step) {
            tap.push(c);
        }
        tap.finish()
    }

    const ANTHROPIC: &str = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":12,",
        "\"cache_read_input_tokens\":100,\"cache_creation_input_tokens\":7,\"output_tokens\":1}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"hi\"}}\n\n",
        "event: message_delta\r\n",
        "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":42}}\r\n\r\n",
    );

    #[test]
    fn anthropic_sse_any_chunk_boundary() {
        for step in [1, 2, 3, 7, 50, 10_000] {
            let u = feed(ANTHROPIC, step);
            assert_eq!(u.input_tokens, Some(12), "step {step}");
            assert_eq!(u.cache_read_tokens, Some(100));
            assert_eq!(u.cache_write_tokens, Some(7));
            assert_eq!(u.output_tokens, Some(42));
        }
    }

    #[test]
    fn openai_chat_stream_normalises_cached() {
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}],\"usage\":null}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":20,",
            "\"prompt_tokens_details\":{\"cached_tokens\":800}}}\n\n",
            "data: [DONE]\n\n",
        );
        let u = feed(sse, 5);
        assert_eq!(u.input_tokens, Some(200));
        assert_eq!(u.cache_read_tokens, Some(800));
        assert_eq!(u.output_tokens, Some(20));
    }

    #[test]
    fn openai_cache_writes_are_not_new_input() {
        let sse = concat!(
            "event: response.completed\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":12000,",
            "\"input_tokens_details\":{\"cached_tokens\":4000,\"cache_write_tokens\":7000},",
            "\"output_tokens\":9}}}\n\n",
        );
        let u = feed(sse, 11);
        assert_eq!(u.input_tokens, Some(1000));
        assert_eq!(u.cache_read_tokens, Some(4000));
        assert_eq!(u.cache_write_tokens, Some(7000));
        let chat = parse_usage_obj(
            &serde_json::json!({"prompt_tokens": 10, "completion_tokens": 1,
            "prompt_tokens_details": {"cached_tokens": 3, "cache_write_tokens": 20}}),
        );
        assert_eq!(chat.input_tokens, Some(0));
        assert_eq!(chat.cache_write_tokens, Some(20));
    }

    #[test]
    fn responses_completed_event() {
        let sse = concat!(
            "event: response.completed\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":500,",
            "\"input_tokens_details\":{\"cached_tokens\":300},\"output_tokens\":9}}}\n\n",
        );
        let u = feed(sse, 11);
        assert_eq!(u.input_tokens, Some(200));
        assert_eq!(u.cache_read_tokens, Some(300));
        assert_eq!(u.output_tokens, Some(9));
    }

    #[test]
    fn unterminated_last_line_is_flushed() {
        let u = feed(
            "data: {\"usage\":{\"input_tokens\":3,\"output_tokens\":4}}",
            4,
        );
        assert_eq!((u.input_tokens, u.output_tokens), (Some(3), Some(4)));
    }

    #[test]
    fn non_stream_json_for_each_api() {
        let a = parse_json_body(
            br#"{"usage":{"input_tokens":5,"cache_read_input_tokens":2,"output_tokens":3}}"#,
        );
        assert_eq!(
            (a.input_tokens, a.cache_read_tokens, a.output_tokens),
            (Some(5), Some(2), Some(3))
        );
        let c = parse_json_body(
            br#"{"usage":{"prompt_tokens":10,"completion_tokens":1,
                "prompt_tokens_details":{"cached_tokens":4}}}"#,
        );
        assert_eq!((c.input_tokens, c.cache_read_tokens), (Some(6), Some(4)));
        let r = parse_json_body(
            br#"{"usage":{"input_tokens":10,"output_tokens":2,
                "input_tokens_details":{"cached_tokens":10}}}"#,
        );
        assert_eq!((r.input_tokens, r.cache_read_tokens), (Some(0), Some(10)));
        let mut tap = UsageTap::new(false);
        tap.push(br#"{"usage":{"input_tokens":1,"#);
        tap.push(br#""output_tokens":2}}"#);
        assert_eq!(tap.finish().output_tokens, Some(2));
    }

    #[test]
    fn error_type_is_captured() {
        let u = parse_json_body(
            br#"{"type":"error","error":{"type":"rate_limit_error","message":"x"}}"#,
        );
        assert_eq!(u.error.as_deref(), Some("rate_limit_error"));
        assert_eq!(u.input_tokens, None);
        assert_eq!(parse_json_body(b"not json"), Usage::default());
    }

    #[test]
    fn error_type_is_sanitized() {
        assert_eq!(sanitize_error("overloaded_error"), "overloaded_error");
        assert_eq!(sanitize_error("bad type"), "other");
        assert_eq!(sanitize_error("Upper"), "other");
        assert_eq!(sanitize_error(""), "other");
        assert_eq!(sanitize_error(&"a".repeat(65)), "other");
        assert_eq!(sanitize_error(&"a".repeat(64)), "a".repeat(64));
    }
}
