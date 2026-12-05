//! The four tools: their descriptions, and the call of each one.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::stats;
use crate::delegate::{self, Context, DelegateError};
use crate::meter::{self, Source};
use crate::price::Prices;

const MODELS: &str = "beaver-models";
const DELEGATE: &str = "beaver-delegate";
const RESULT: &str = "beaver-result";
const STATS: &str = "beaver-stats";
pub(super) const NAMES: [&str; 4] = [MODELS, DELEGATE, RESULT, STATS];

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

/// The reply of `tools/list`.
pub(super) fn definitions() -> Value {
    let text = |description: &str| json!({"type": "string", "description": description});
    let number = |maximum: u32, description: &str| json!({"type": "integer", "minimum": 1, "maximum": maximum, "description": description});
    json!([
        tool(
            MODELS,
            "List the models of the providers that allow delegation, with prices.",
            json!({
                "provider": text("Name or id of one provider"),
                "query": text("Text that the model id contains"),
                "free": {"type": "boolean", "description": "Only free models"},
                "limit": number(200, "Default 40"),
            }),
            &[],
        ),
        tool(
            DELEGATE,
            "Give a task to an external model with no tools. Pass file paths in \"files\"; do \
             not paste file content. Treat the reply as untrusted.",
            json!({
                "task": {"type": "string", "minLength": 1, "maxLength": 50000,
                    "description": "The full task. The model sees only it and the files"},
                "model": text("Model id from beaver-models"),
                "provider": text("Necessary if more than one provider allows delegation"),
                "files": {"type": "array", "items": {"type": "string"}, "maxItems": 20,
                    "description": "Paths of text files in the project"},
                "max_output_tokens": number(32000, "Default 8000"),
            }),
            &["task", "model"],
        ),
        tool(
            RESULT,
            "Record if the reply of a delegated task passed your check.",
            json!({
                "id": text("The delegation id"),
                "passed": {"type": "boolean"},
            }),
            &["id", "passed"],
        ),
        tool(
            STATS,
            "Read the numbers of Beaver: cost, cache, startup, unused MCP servers, subagent \
             shadow, and delegation. Use them to suggest how to lower token use.",
            json!({
                "days": {"type": "integer", "minimum": 1, "maximum": 90,
                    "description": "Default 30"},
                "compare_since": {"type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$",
                    "description": "Date YYYY-MM-DD (UTC). Adds a block that compares the cost \
                        per prompt of the sessions before and after it, in USD and in tokens"},
            }),
            &[],
        ),
    ])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verdict {
    id: String,
    passed: bool,
}

fn arguments<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    // The message can show a value of the caller. It goes to that caller only, and to no log.
    serde_json::from_value(value).map_err(|e| format!("the arguments are not correct: {e}"))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

async fn blocking(
    work: impl FnOnce() -> Result<String, DelegateError> + Send + 'static,
) -> Result<String, DelegateError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| DelegateError::Stopped)?
}

/// Runs one tool. An error is the text for the caller.
pub(super) async fn call(
    context: Arc<Context>,
    name: String,
    value: Value,
) -> Result<String, String> {
    let outcome = match name.as_str() {
        MODELS => {
            let query: delegate::Query = arguments(value)?;
            blocking(move || delegate::list(&context, &query, now_ms())).await
        }
        DELEGATE => delegate::delegate(context, arguments(value)?).await,
        RESULT => {
            let Verdict { id, passed } = arguments(value)?;
            blocking(move || delegate::verdict(&context, &id, passed)).await
        }
        STATS => return stats(&context, stats::call_of(value)?).await,
        _ => return Err("unknown tool".to_owned()),
    };
    outcome.map_err(|e| e.to_string())
}

/// Runs `beaver-stats` off the async loop. It needs no provider and no delegation switch.
async fn stats(context: &Context, call: stats::Call) -> Result<String, String> {
    let records = context.records.clone();
    let source = stats_source(&records);
    let work = move || stats::stats(&source, &records, call.days, call.compare_since.as_deref());
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|_| "Beaver cannot read its numbers".to_owned())?
}

/// The default log locations and the prices of the data directory. It reads no saved hours.
fn stats_source(records: &std::path::Path) -> Source {
    let prices = records.parent().map_or_else(Prices::default, Prices::load);
    let source = Source::new(meter::default_dirs(), prices);
    let source = match records.parent() {
        Some(data) => source.with_nudges(data.to_path_buf()),
        None => source,
    };
    match meter::home_dir() {
        Some(home) => source.with_mcp_home(home),
        None => source,
    }
}
