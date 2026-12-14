//! A small MCP server: JSON-RPC 2.0, one JSON object on each line. This part reads one message.
//! It is pure.

use serde_json::{Value, json};

mod server;
mod stats;
mod tools;

#[cfg(test)]
mod tests;

pub use server::run;

/// The protocol versions that Beaver accepts.
const VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
const DEFAULT_VERSION: &str = "2025-06-18";

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const NO_METHOD: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INTERNAL_ERROR: i32 = -32603;

/// What the server does with one line.
#[derive(Debug)]
enum Action {
    Reply(Value),
    Call {
        id: Value,
        name: String,
        arguments: Value,
    },
    /// The tool list. The server decides what it holds.
    List(Value),
    /// Stop the call with this request id.
    Cancel(Value),
    Nothing,
}

fn success(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The reply of a tool call. A tool that fails gives a result with `isError`.
fn tool_reply(id: &Value, outcome: Result<String, String>) -> Value {
    let is_error = outcome.is_err();
    let text = outcome.unwrap_or_else(|error| error);
    let content = json!([{"type": "text", "text": text}]);
    success(id, json!({"content": content, "isError": is_error}))
}

fn initialize(params: Option<&Value>) -> Value {
    let asked = params.and_then(|p| p.get("protocolVersion")?.as_str());
    let version = asked.filter(|v| VERSIONS.contains(v));
    json!({
        "protocolVersion": version.unwrap_or(DEFAULT_VERSION),
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "beaver", "version": env!("CARGO_PKG_VERSION")},
    })
}

/// The reply of `tools/list`. With no saved provider the delegation tools cannot work, so the
/// list holds only the tool of the numbers: the model reads less tool text.
fn tool_list(id: &Value, has_provider: bool) -> Value {
    let tools = if has_provider {
        tools::definitions()
    } else {
        tools::numbers_only()
    };
    success(id, json!({"tools": tools}))
}

fn call(id: Value, params: Option<&Value>) -> Action {
    let name = params.and_then(|p| p.get("name")?.as_str());
    let Some(name) = name.filter(|name| tools::NAMES.contains(name)) else {
        return Action::Reply(failure(&id, INVALID_PARAMS, "unknown tool"));
    };
    let arguments = params.and_then(|p| p.get("arguments"));
    let arguments = arguments.filter(|a| !a.is_null()).cloned();
    Action::Call {
        id,
        name: name.to_owned(),
        arguments: arguments.unwrap_or_else(|| json!({})),
    }
}

/// Reads one line of the client.
fn handle(line: &[u8]) -> Action {
    if line.trim_ascii().is_empty() {
        return Action::Nothing;
    }
    let Ok(message) = serde_json::from_slice::<Value>(line) else {
        return Action::Reply(failure(&Value::Null, PARSE_ERROR, "the line is not JSON"));
    };
    let id = message.get("id");
    let method = message.get("method").and_then(Value::as_str);
    let params = message.get("params");
    let invalid = || {
        let message = "the message is not a JSON-RPC 2.0 request";
        Action::Reply(failure(&Value::Null, INVALID_REQUEST, message))
    };
    let reply = message.get("result").is_some() || message.get("error").is_some();
    if !message.is_object() || message.get("jsonrpc").is_none_or(|v| v != "2.0") {
        return invalid();
    }
    let Some(method) = method else {
        return if reply { Action::Nothing } else { invalid() };
    };
    let Some(id) = id else {
        // A notification gets no reply.
        let cancel = params.and_then(|p| p.get("requestId"));
        return match cancel.filter(|_| method == "notifications/cancelled") {
            Some(id) => Action::Cancel(id.clone()),
            None => Action::Nothing,
        };
    };
    if !id.is_string() && !id.is_number() {
        return invalid();
    }
    match method {
        "initialize" => Action::Reply(success(id, initialize(params))),
        "ping" => Action::Reply(success(id, json!({}))),
        "tools/list" => Action::List(id.clone()),
        "tools/call" => call(id.clone(), params),
        _ => Action::Reply(failure(id, NO_METHOD, "unknown method")),
    }
}
