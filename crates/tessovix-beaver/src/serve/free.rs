//! "Free only": with such a key, a request goes out only for a free model of the provider. Each
//! doubt refuses the request. The check is pure.

use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use serde::de::value::MapAccessDeserializer;
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::error_response;
use crate::models::ModelList;
use crate::providers::Upstream;

#[cfg(test)]
mod tests;

const OLD_LIST: &str = "Free only: Beaver has no model list of this provider from the last 24 \
     hours. Update the model list on the Providers page of Beaver.";
const NOT_FREE: &str = "Free only: the model is not a free model of this provider. Select a \
     free model, or turn off \"Free only\" on the Providers page of Beaver.";
const COMPRESSED: &str = "Free only: Beaver cannot check a compressed body. Turn off the request \
     compression of your agent.";
const UNREADABLE: &str = "Free only: Beaver cannot check this request. Send one JSON object \
     that names one free model, with no repeated field.";
const EXTRA: &str = "Free only: the request asks for other models, a preset, a plugin, a web \
     search, or a tool of the provider. These can cost money. Remove them.";
const OTHER_PATH: &str = "Free only: Beaver sends a request only to the chat completions, \
     Messages, and Responses paths of the provider.";

/// The paths that can get a request that is not a read. Each one names a model in its body.
const MODEL_PATHS: [&str; 5] = [
    "/v1/chat/completions",
    "/v1/messages",
    "/v1/messages/count_tokens",
    "/v1/responses",
    "/v1/responses/input_tokens",
];

/// The fields that the check reads. A name in a different case counts as the same field for
/// some providers.
const TOP_FIELDS: [&str; 8] = [
    "model",
    "models",
    "plugins",
    "web_search_options",
    "tools",
    "preset",
    "fallbacks",
    "fallback_models",
];
const TOOL_FIELDS: [&str; 1] = ["type"];
/// The tool types that the client runs.
const CLIENT_TOOLS: [&str; 2] = ["function", "custom"];

/// A JSON object, and not an array that serde also reads into a struct.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Only<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Only<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        deserializer.deserialize_map(Only(PhantomData))
    }
}

/// A repeated field is an error of the derived reader.
#[derive(Deserialize)]
struct Fields {
    model: String,
    models: Option<Value>,
    plugins: Option<Value>,
    web_search_options: Option<Value>,
    preset: Option<Value>,
    fallbacks: Option<Value>,
    fallback_models: Option<Value>,
    tools: Option<Vec<Object<Tool>>>,
}

#[derive(Deserialize)]
struct Tool {
    /// `Some` for each value that is present, also for `null`.
    #[serde(rename = "type", default, deserialize_with = "present")]
    kind: Option<Value>,
}

fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

/// What Beaver does with a request of a "free only" key.
#[derive(Debug, PartialEq)]
enum Verdict {
    Forward,
    /// Beaver replies itself with this model list.
    List(Value),
    Refuse(&'static str),
}

/// True if a key of `object` is one of `fields` in a different case.
fn odd_case(object: &HashMap<String, IgnoredAny>, fields: &[&str]) -> bool {
    object.keys().any(|key| {
        // The long s is the one other letter that folds to a letter of these names.
        let folded = key.to_lowercase().replace('\u{17f}', "s");
        fields.contains(&folded.as_str()) && !fields.contains(&key.as_str())
    })
}

/// True for no value, an empty list, an empty object, or empty text.
fn is_empty(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::Array(list)) => list.is_empty(),
        Some(Value::Object(object)) => object.is_empty(),
        Some(Value::String(text)) => text.is_empty(),
        Some(_) => false,
    }
}

/// Reads the model of a body that asks for nothing that can cost money.
fn model_of(headers: &HeaderMap, body: &[u8]) -> Result<String, &'static str> {
    let mut encodings = headers.get_all(header::CONTENT_ENCODING).iter();
    if !encodings.all(|v| v.as_bytes().eq_ignore_ascii_case(b"identity")) {
        return Err(COMPRESSED);
    }
    let json_type = |value: &HeaderValue| {
        let text = value.to_str().unwrap_or_default();
        let kind = text.split(';').next().unwrap_or_default();
        kind.trim().eq_ignore_ascii_case("application/json")
    };
    if !headers.get_all(header::CONTENT_TYPE).iter().all(json_type) {
        return Err(UNREADABLE);
    }
    let Object(fields) = serde_json::from_slice::<Object<Fields>>(body).map_err(|_| UNREADABLE)?;
    type Keys = HashMap<String, IgnoredAny>;
    #[derive(Deserialize)]
    struct Names {
        #[serde(default)]
        tools: Option<Vec<Keys>>,
        #[serde(flatten)]
        rest: Keys,
    }
    let names: Names = serde_json::from_slice(body).map_err(|_| UNREADABLE)?;
    let tools = names.tools.unwrap_or_default();
    if odd_case(&names.rest, &TOP_FIELDS) || tools.iter().any(|t| odd_case(t, &TOOL_FIELDS)) {
        return Err(UNREADABLE);
    }
    // An empty object of `web_search_options` starts a search, so only `null` passes.
    let search = !matches!(fields.web_search_options, None | Some(Value::Null));
    let foreign_tool = fields.tools.iter().flatten().any(|Object(tool)| {
        let kind = tool.kind.as_ref();
        kind.is_some_and(|kind| !CLIENT_TOOLS.iter().any(|ok| kind == ok))
    });
    let others = [
        fields.models,
        fields.plugins,
        fields.preset,
        fields.fallbacks,
        fields.fallback_models,
    ];
    if search || foreign_tool || !others.iter().all(|value| is_empty(value.as_ref())) {
        return Err(EXTRA);
    }
    Ok(fields.model)
}

/// The decision for one request. `list` is the model list of the provider.
fn check(
    list: Option<&ModelList>,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
    now_ms: u64,
) -> Verdict {
    let read = method == Method::GET || method == Method::HEAD;
    let models = method == Method::GET && path.trim_end_matches('/') == "/v1/models";
    if read && !models {
        return Verdict::Forward;
    }
    if !read && !MODEL_PATHS.contains(&path.strip_suffix('/').unwrap_or(path)) {
        return Verdict::Refuse(OTHER_PATH);
    }
    let Some(list) = list.filter(|list| list.is_fresh(now_ms)) else {
        return Verdict::Refuse(OLD_LIST);
    };
    if models {
        let data: Vec<_> = list
            .models
            .iter()
            .filter(|(_, model)| model.free)
            .map(|(id, _)| {
                json!({"id": id, "object": "model", "created": 0, "owned_by": "provider"})
            })
            .collect();
        return Verdict::List(json!({"object": "list", "data": data}));
    }
    match model_of(headers, body) {
        Ok(model) if list.is_free(&model) => Verdict::Forward,
        Ok(_) => Verdict::Refuse(NOT_FREE),
        Err(reason) => Verdict::Refuse(reason),
    }
}

/// The reply of Beaver, if this request must not go to the provider.
pub(super) fn stop(
    upstream: &Upstream,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: &Bytes,
    now_ms: u64,
) -> Option<Response> {
    if !upstream.free_only {
        return None;
    }
    let list = upstream.list.as_deref();
    match check(list, method, path, headers, body, now_ms) {
        Verdict::Forward => None,
        Verdict::List(reply) => {
            let mut response = Response::new(Body::from(reply.to_string()));
            let json = HeaderValue::from_static("application/json");
            response.headers_mut().insert(header::CONTENT_TYPE, json);
            Some(response)
        }
        Verdict::Refuse(reason) => {
            tracing::warn!("refused a request: free only");
            Some(error_response(
                StatusCode::FORBIDDEN,
                reason,
                "permission_error",
            ))
        }
    }
}
