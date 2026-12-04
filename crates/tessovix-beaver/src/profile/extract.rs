//! Feature extraction from a parsed request body (pure).

use serde_json::Value;

use super::{Api, Features};

/// Characters in all string values (not keys) of `v`; image payloads are skipped.
fn count_chars(v: &Value) -> u64 {
    match v {
        Value::String(s) => s.chars().count() as u64,
        Value::Array(a) => a.iter().map(count_chars).sum(),
        Value::Object(o) if is_image(o.get("type")) => 0,
        Value::Object(o) => o.values().map(count_chars).sum(),
        _ => 0,
    }
}

fn is_image(t: Option<&Value>) -> bool {
    matches!(
        t.and_then(Value::as_str),
        Some("image" | "input_image" | "image_url")
    )
}

/// Concatenated text of a string or an array of `{text}` blocks.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Per-message counts shared by all three shapes.
#[derive(Default)]
struct MsgScan {
    tool_results: u64,
    image: bool,
    human: bool,
}

fn scan_message(role: &str, content: Option<&Value>) -> MsgScan {
    let mut s = MsgScan::default();
    let mut other = false;
    match content {
        Some(Value::Array(blocks)) => {
            for b in blocks {
                let t = b.get("type").and_then(Value::as_str);
                if t == Some("tool_result") {
                    s.tool_results += 1;
                } else {
                    other = true;
                }
                s.image |= is_image(b.get("type"));
            }
        }
        Some(Value::String(_)) => other = true,
        _ => {}
    }
    s.human = role == "user" && other;
    s
}

/// Extracts features from a parsed request body.
pub fn extract(api: Api, body: &Value) -> Features {
    let mut f = Features {
        model: body
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        stream: body.get("stream").and_then(Value::as_bool).unwrap_or(false),
        ..Features::default()
    };
    let tools = body.get("tools");
    f.tool_count = tools
        .and_then(Value::as_array)
        .map_or(0, |a| a.len() as u64);
    let (system, msgs_key, max_key) = match api {
        Api::AnthropicMessages => (body.get("system"), "messages", "max_tokens"),
        Api::OpenaiResponses => (body.get("instructions"), "input", "max_output_tokens"),
        Api::OpenaiChat => (None, "messages", "max_tokens"),
    };
    f.max_tokens = body
        .get(max_key)
        .or_else(|| body.get("max_completion_tokens"))
        .and_then(Value::as_u64);
    let msgs = body.get(msgs_key);
    let mut est = tools.map_or(0, count_chars);
    if let Some(s) = system {
        est += count_chars(s);
        f.system_text = text_of(s);
    }
    match msgs {
        Some(Value::Array(items)) => {
            est += scan_items(api, items, &mut f);
        }
        Some(Value::String(s)) => {
            est += s.chars().count() as u64;
            f.message_count = 1;
            f.user_turns = 1;
            f.first_user_text = s.clone();
        }
        _ => {}
    }
    f.script = msgs.and_then(super::script::of_messages);
    f.system_chars = f.system_text.chars().count() as u64;
    f.est_input_tokens = est / 4;
    f.working_dir = working_dir(&f.system_text);
    f.metadata_user_id = body
        .get("metadata")
        .and_then(|m| m.get("user_id"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    f
}

/// Scans message items; returns their character count. OpenAI chat system messages are folded
/// into `system_text`/`system_chars` instead of the message count.
fn scan_items(api: Api, items: &[Value], f: &mut Features) -> u64 {
    let mut chars = 0;
    for m in items {
        chars += count_chars(m);
        let role = m.get("role").and_then(Value::as_str).unwrap_or_default();
        let kind = m.get("type").and_then(Value::as_str).unwrap_or_default();
        if api == Api::OpenaiChat && (role == "system" || role == "developer") {
            let t = text_of(m.get("content").unwrap_or(&Value::Null));
            if !f.system_text.is_empty() {
                f.system_text.push('\n');
            }
            f.system_text.push_str(&t);
            continue;
        }
        f.message_count += 1;
        if kind == "function_call_output" || role == "tool" {
            f.tool_result_count += 1;
        }
        let scan = scan_message(role, m.get("content"));
        f.tool_result_count += scan.tool_results;
        f.has_image |= scan.image;
        if scan.human {
            f.user_turns += 1;
            if f.first_user_text.is_empty() {
                f.first_user_text = text_of(m.get("content").unwrap_or(&Value::Null));
            }
        }
    }
    chars
}

/// Value after the first (case-insensitive) "working directory:" in `text`, up to end of line.
fn working_dir(text: &str) -> Option<String> {
    const KEY: &str = "working directory:";
    let pos = text.to_ascii_lowercase().find(KEY)?;
    let line = text[pos + KEY.len()..].lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}
