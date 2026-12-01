#![allow(clippy::unwrap_used, reason = "test code")]

use std::collections::BTreeMap;

use axum::http::{HeaderMap, HeaderValue, Method, header};
use serde_json::{Value, json};

use super::{Verdict, check};
use crate::models::{Model, ModelList, STALE_MS};

const NOW: u64 = 10_000_000_000;
const CHAT: &str = "/v1/chat/completions";

fn list() -> ModelList {
    let free = Model {
        free: true,
        ..Model::default()
    };
    ModelList {
        base_url: "https://a.example".to_owned(),
        attempted_ms: NOW,
        fetched_ms: Some(NOW),
        error: None,
        models: BTreeMap::from([
            ("free-a".to_owned(), free),
            ("free-b".to_owned(), free),
            ("paid".to_owned(), Model::default()),
        ]),
    }
}

fn post(body: &str) -> Verdict {
    let list = list();
    check(
        Some(&list),
        &Method::POST,
        CHAT,
        &HeaderMap::new(),
        body.as_bytes(),
        NOW,
    )
}

fn refused(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Refuse(_))
}

#[test]
fn only_a_free_model_of_the_list_passes() {
    assert_eq!(
        post(r#"{"model":"free-a","messages":[]}"#),
        Verdict::Forward
    );
    for body in [
        json!({"model": "paid"}),
        json!({"model": "unknown"}),
        json!({"model": "Free-a"}),
        json!({"model": "free-a "}),
        json!({"model": "free-a:online"}),
        json!({"model": 1}),
        json!({"model": null}),
        json!({"model": ["free-a"]}),
        json!({"messages": []}),
        json!(["free-a"]),
        json!(["free-a", null, null, null, null]),
        json!("free-a"),
    ] {
        assert!(refused(&post(&body.to_string())), "{body}");
    }
}

#[test]
fn a_repeated_key_or_a_key_in_another_case_is_refused() {
    for body in [
        r#"{"model":"free-a","model":"paid"}"#,
        r#"{"model":"paid","model":"free-a"}"#,
        r#"{"model":"free-a","model":"free-a"}"#,
        r#"{"model":"free-a","model":"paid"}"#,
        r#"{"model":"free-a","Model":"paid"}"#,
        r#"{"model":"free-a","MODELS":["paid"]}"#,
        r#"{"model":"free-a","Tools":[{"type":"web_search"}]}"#,
        "{\"model\":\"free-a\",\"model\u{17f}\":[\"paid\"]}",
        r#"{"model":"free-a","tools":[],"tools":[{"type":"web_search"}]}"#,
        r#"{"model":"free-a","tools":[{"type":"function","type":"web_search"}]}"#,
        r#"{"model":"free-a","tools":[{"type":"function","Type":"web_search"}]}"#,
        r#"{"model":"free-a","plugins":null,"plugins":[{"id":"web"}]}"#,
    ] {
        assert!(refused(&post(body)), "{body}");
    }
}

#[test]
fn a_body_that_is_not_json_is_refused() {
    for body in [
        "",
        "model=free-a",
        r#"{"model":"free-a""#,
        r#"{"model":"free-a"}{"model":"paid"}"#,
        "\u{feff}{\"model\":\"free-a\"}",
    ] {
        assert!(refused(&post(body)), "{body}");
    }
}

#[test]
fn another_model_a_plugin_or_a_web_search_is_refused() {
    let with = |name: &str, value: Value| {
        let mut body = json!({"model": "free-a"});
        body[name] = value;
        post(&body.to_string())
    };
    for name in ["models", "plugins"] {
        for empty in [json!(null), json!([]), json!({}), json!("")] {
            assert_eq!(with(name, empty), Verdict::Forward, "{name}");
        }
        for full in [
            json!(["paid"]),
            json!({"id": "web"}),
            json!("x"),
            json!(0),
            json!(false),
        ] {
            assert!(refused(&with(name, full.clone())), "{name} {full}");
        }
    }
    assert_eq!(with("web_search_options", json!(null)), Verdict::Forward);
    // An empty object starts a web search with the default values.
    for value in [
        json!({}),
        json!({"search_context_size": "low"}),
        json!([1]),
        json!(true),
    ] {
        assert!(
            refused(&with("web_search_options", value.clone())),
            "{value}"
        );
    }
}

#[test]
fn a_preset_or_a_fallback_model_is_refused() {
    for name in ["preset", "fallbacks", "fallback_models"] {
        let with = |name: &str, value: &Value| {
            let mut body = json!({"model": "free-a"});
            body[name] = value.clone();
            post(&body.to_string())
        };
        for empty in [json!(null), json!([]), json!({}), json!("")] {
            assert_eq!(with(name, &empty), Verdict::Forward, "{name} {empty}");
        }
        for full in [
            json!("x"),
            json!(["paid"]),
            json!({"model": "paid"}),
            json!(false),
        ] {
            assert!(refused(&with(name, &full)), "{name} {full}");
        }
        assert!(refused(&with(&name.to_uppercase(), &json!("x"))), "{name}");
        let twice = format!(r#"{{"model":"free-a","{name}":null,"{name}":["paid"]}}"#);
        assert!(refused(&post(&twice)), "{name}");
    }
    let long_s = "{\"model\":\"free-a\",\"pre\u{17f}et\":\"x\"}";
    assert!(refused(&post(long_s)));
}

#[test]
fn only_a_model_path_can_send_a_request_that_is_not_a_read() {
    let list = list();
    let body = br#"{"model":"free-a"}"#;
    let at = |path: &str| {
        let headers = HeaderMap::new();
        check(Some(&list), &Method::POST, path, &headers, body, NOW)
    };
    for path in [
        "/v1/chat/completions",
        "/v1/messages",
        "/v1/messages/count_tokens",
        "/v1/responses",
        "/v1/responses/input_tokens",
    ] {
        assert_eq!(at(path), Verdict::Forward, "{path}");
        assert_eq!(at(&format!("{path}/")), Verdict::Forward, "{path}/");
        assert!(refused(&at(&format!("{path}//"))), "{path}//");
        assert!(refused(&at(&format!("{path}/x"))), "{path}/x");
    }
    for path in [
        "/v1",
        "/v1/models",
        "/v1/files",
        "/v1/images/generations",
        "/v1/completions",
        "/v1/embeddings",
        "/v1/messages/batches",
        "/v1//messages",
        "/v1/Messages",
        "/v1/message%73",
    ] {
        assert!(refused(&at(path)), "{path}");
    }
}

#[test]
fn only_a_tool_that_the_client_runs_passes() {
    let tools = |tools: Value| post(&json!({"model": "free-a", "tools": tools}).to_string());
    for ok in [
        json!(null),
        json!([]),
        json!([{"type": "function", "function": {"name": "f"}}]),
        json!([{"type": "custom", "name": "c"}, {"name": "read", "input_schema": {}}]),
    ] {
        assert_eq!(tools(ok.clone()), Verdict::Forward, "{ok}");
    }
    for bad in [
        json!([{"type": "web_search"}]),
        json!([{"type": "web_search_20250305", "name": "web_search"}]),
        json!([{"type": "function"}, {"type": "mcp"}]),
        json!([{"type": "openrouter:web_search"}]),
        json!([{"type": "Function"}]),
        json!([{"type": null}]),
        json!([{"type": 1}]),
        json!([["function"]]),
        json!(["web_search"]),
        json!({"type": "web_search"}),
    ] {
        assert!(refused(&tools(bad.clone())), "{bad}");
    }
}

#[test]
fn a_compressed_body_or_another_content_type_is_refused() {
    let list = list();
    let body = br#"{"model":"free-a"}"#;
    let with = |name: header::HeaderName, value: &'static str| {
        let mut headers = HeaderMap::new();
        headers.insert(name, HeaderValue::from_static(value));
        check(Some(&list), &Method::POST, CHAT, &headers, body, NOW)
    };
    for value in ["gzip", "zstd", "br", "identity, gzip", ""] {
        assert!(refused(&with(header::CONTENT_ENCODING, value)), "{value}");
    }
    assert_eq!(with(header::CONTENT_ENCODING, "identity"), Verdict::Forward);
    for value in ["application/json", "Application/JSON; charset=utf-8"] {
        assert_eq!(
            with(header::CONTENT_TYPE, value),
            Verdict::Forward,
            "{value}"
        );
    }
    for value in [
        "text/plain",
        "multipart/form-data; boundary=x",
        "application/jsonx",
    ] {
        assert!(refused(&with(header::CONTENT_TYPE, value)), "{value}");
    }
}

#[test]
fn no_list_or_an_old_list_refuses() {
    let body = br#"{"model":"free-a"}"#;
    let headers = HeaderMap::new();
    let old = list();
    for (list, now) in [(None, NOW), (Some(&old), NOW + STALE_MS + 1)] {
        for (method, path) in [(Method::POST, CHAT), (Method::GET, "/v1/models")] {
            assert!(refused(&check(list, &method, path, &headers, body, now)));
        }
    }
    let verdict = check(
        Some(&old),
        &Method::POST,
        CHAT,
        &headers,
        body,
        NOW + STALE_MS,
    );
    assert_eq!(verdict, Verdict::Forward);
}

#[test]
fn each_method_but_get_and_head_needs_a_free_model() {
    let list = list();
    let headers = HeaderMap::new();
    for method in [
        Method::POST,
        Method::PUT,
        Method::PATCH,
        Method::DELETE,
        Method::OPTIONS,
    ] {
        for path in [CHAT, "/v1/models", "/v1/files"] {
            let verdict = check(Some(&list), &method, path, &headers, b"", NOW);
            assert!(refused(&verdict), "{method} {path}");
        }
    }
    for method in [Method::GET, Method::HEAD] {
        let verdict = check(None, &method, "/v1/files", &headers, b"", NOW);
        assert_eq!(verdict, Verdict::Forward);
    }
    assert_eq!(
        check(None, &Method::HEAD, "/v1/models", &headers, b"", NOW),
        Verdict::Forward
    );
}

#[test]
fn the_model_route_lists_only_the_free_models() {
    let list = list();
    for path in ["/v1/models", "/v1/models/"] {
        let verdict = check(Some(&list), &Method::GET, path, &HeaderMap::new(), b"", NOW);
        let Verdict::List(reply) = verdict else {
            panic!("{verdict:?}");
        };
        let model =
            |id: &str| json!({"id": id, "object": "model", "created": 0, "owned_by": "provider"});
        assert_eq!(
            reply,
            json!({"object": "list", "data": [model("free-a"), model("free-b")]})
        );
    }
}
