//! "Free only", the model route, and the list prices. Each server is a fake on this machine.
//! Each key and model is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

#[allow(dead_code, reason = "each test file uses a part of the rig")]
mod common;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use common::{CLIENT_KEY, PROVIDER_KEY, Rig};
use reqwest::Method;
use serde_json::{Value, json};
use tessovix_beaver::models::update_due;

const CHAT: &str = "/v1/chat/completions";
const HOUR_MS: u64 = 3_600_000;
/// The two paid names have a Beaver price too, which the list price replaces.
const LIST: &str = r#"{"data":[
    {"id":"vendor/free","access_tier":"free"},
    {"id":"claude-opus-5","pricing":{"unit":"per_1m_tokens","input":7,"output":9}},
    {"id":"claude-sonnet-5","pricing":{"unit":"per_1m_tokens","input":0,"output":0},
        "access_tier":"free"}]}"#;
const USAGE: &str = r#"{"usage":{"input_tokens":1000}}"#;

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    u64::try_from(since.as_millis()).unwrap()
}

/// The proxy gets the list of its provider, as at a time `hours_ago`.
async fn update(rig: &Rig, reply: &str, hours_ago: u64, at_start: bool) {
    rig.provider.reply_with(reply);
    let now = now_ms() - hours_ago * HOUR_MS;
    update_due(&Arc::new(rig.store()), rig.port(), now, at_start).await;
    rig.provider.reply_with(USAGE);
}

fn free_only(rig: &Rig, on: bool) {
    let file = rig.store().read().unwrap().unwrap();
    let key = &file.providers[0].keys[0];
    rig.change(
        json!({"action": "update_key", "provider": rig.provider_id(), "key_id": key.id,
        "name": "main", "enabled": true, "free_only": on}),
    );
}

fn refused((status, body): (u16, Value)) -> String {
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["error"]["type"], "permission_error");
    body["error"]["message"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_free_only_key_sends_only_a_free_model() {
    let rig = Rig::start().await;
    free_only(&rig, true);
    update(&rig, LIST, 0, false).await;
    let seen = rig.provider.last();
    assert_eq!(seen.path, "/base/v1/models");
    assert_eq!(
        seen.all("authorization"),
        [format!("Bearer {PROVIDER_KEY}")]
    );
    rig.settle().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    for path in [
        CHAT,
        "/v1/responses",
        "/v1/messages",
        "/v1/messages/count_tokens",
    ] {
        for model in ["claude-opus-5", "unknown", "vendor/free:online"] {
            let message = refused(rig.model(path, model, &headers).await);
            assert!(message.contains("not a free model"), "{message}");
        }
    }
    refused(rig.send(Method::DELETE, "/v1/files/1", &headers).await);
    assert_eq!(rig.total(), 1);
    for path in [CHAT, "/v1/messages"] {
        assert_eq!(rig.model(path, "vendor/free", &headers).await.0, 200);
    }
    assert_eq!(rig.provider.count(), 3);
    // A refused request has no profile row.
    assert_eq!(rig.profile_text(2).await.lines().count(), 2);
}

#[tokio::test]
async fn beaver_answers_the_model_route_with_the_free_models() {
    let rig = Rig::start().await;
    free_only(&rig, true);
    update(&rig, LIST, 0, false).await;
    rig.settle().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    let (status, body) = rig.send(Method::GET, "/v1/models", &headers).await;
    assert_eq!(status, 200);
    assert_eq!(body["object"], "list");
    let ids: Vec<_> = body["data"].as_array().unwrap().iter().collect();
    assert_eq!(
        ids.iter().map(|m| &m["id"]).collect::<Vec<_>>(),
        ["claude-sonnet-5", "vendor/free"]
    );
    assert_eq!(rig.total(), 1);
    // A different read goes to the provider.
    assert_eq!(rig.send(Method::GET, "/v1/files", &headers).await.0, 200);
    assert_eq!(rig.total(), 2);
}

#[tokio::test]
async fn without_free_only_the_model_route_and_each_model_go_to_the_provider() {
    let rig = Rig::start().await;
    update(&rig, LIST, 0, false).await;
    rig.settle().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    let (status, body) = rig.send(Method::GET, "/v1/models", &headers).await;
    assert_eq!(
        (status, &body["usage"]["input_tokens"]),
        (200, &json!(1000))
    );
    assert_eq!(rig.model(CHAT, "claude-opus-5", &headers).await.0, 200);
    assert_eq!(rig.provider.count(), 3);
}

#[tokio::test]
async fn no_list_or_an_old_list_sends_nothing() {
    for hours_ago in [None, Some(25)] {
        let rig = Rig::start().await;
        free_only(&rig, true);
        if let Some(hours) = hours_ago {
            update(&rig, LIST, hours, false).await;
        }
        rig.settle().await;
        let before = rig.total();
        let headers = [("x-api-key", rig.beaver.as_str())];
        let message = refused(rig.model(CHAT, "vendor/free", &headers).await);
        assert!(message.contains("last 24 hours"), "{message}");
        refused(rig.send(Method::GET, "/v1/models", &headers).await);
        assert_eq!(rig.total(), before);
    }
}

#[tokio::test]
async fn the_local_model_and_the_key_of_the_client_have_no_free_rule() {
    let rig = Rig::start().await;
    free_only(&rig, true);
    rig.settle().await;
    let beaver = [("x-api-key", rig.beaver.as_str())];
    assert_eq!(rig.local_model(&beaver).await.0, 200);
    assert_eq!(rig.engine.count(), 1);
    let client = [("x-api-key", CLIENT_KEY)];
    assert_eq!(rig.model(CHAT, "claude-opus-5", &client).await.0, 200);
    assert_eq!((rig.default.count(), rig.provider.count()), (1, 0));
}

#[tokio::test]
async fn a_repeated_model_field_or_a_compressed_body_sends_nothing() {
    let rig = Rig::start().await;
    free_only(&rig, true);
    update(&rig, LIST, 0, false).await;
    rig.settle().await;
    let url = format!("http://127.0.0.1:{}{CHAT}", rig.port());
    let send = |body: &'static str, encoding: Option<&'static str>| {
        let mut request = reqwest::Client::new()
            .post(&url)
            .header("x-api-key", &rig.beaver)
            .header("content-type", "application/json")
            .body(body);
        if let Some(encoding) = encoding {
            request = request.header("content-encoding", encoding);
        }
        async { request.send().await.unwrap().status().as_u16() }
    };
    let free = r#"{"model":"vendor/free"}"#;
    let twice = r#"{"model":"vendor/free","model":"claude-opus-5"}"#;
    let plugin = r#"{"model":"vendor/free","plugins":[{"id":"web"}]}"#;
    assert_eq!(send(twice, None).await, 403);
    assert_eq!(send(plugin, None).await, 403);
    assert_eq!(send(free, Some("zstd")).await, 403);
    assert_eq!(rig.total(), 1);
    assert_eq!(send(free, None).await, 200);
}

#[tokio::test]
async fn another_path_gets_403_also_for_a_free_model() {
    let rig = Rig::start().await;
    free_only(&rig, true);
    update(&rig, LIST, 0, false).await;
    rig.settle().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    for path in [
        "/v1/images/generations",
        "/v1/search",
        "/v1/messages/batches",
    ] {
        let message = refused(rig.model(path, "vendor/free", &headers).await);
        assert!(message.contains("path"), "{message}");
    }
    assert_eq!(rig.total(), 1);
}

#[tokio::test]
async fn a_method_override_header_stays_in_beaver_for_a_free_only_key() {
    const NAMES: [&str; 3] = [
        "x-http-method-override",
        "x-http-method",
        "x-method-override",
    ];
    for on in [true, false] {
        let rig = Rig::start().await;
        free_only(&rig, on);
        update(&rig, LIST, 0, false).await;
        rig.settle().await;
        let mut headers = vec![("x-api-key", rig.beaver.as_str())];
        headers.extend(NAMES.map(|name| (name, "POST")));
        for (method, path) in [(Method::GET, "/v1/files"), (Method::POST, CHAT)] {
            let (status, _) = match method {
                Method::GET => rig.send(method, path, &headers).await,
                _ => rig.model(path, "vendor/free", &headers).await,
            };
            assert_eq!(status, 200);
            let seen = rig.provider.last();
            for name in NAMES {
                assert_eq!(seen.all(name).is_empty(), on, "{on} {path} {name}");
            }
        }
    }
}

#[tokio::test]
async fn a_failed_try_keeps_the_last_good_list() {
    let rig = Rig::start().await;
    free_only(&rig, true);
    update(&rig, LIST, 7, false).await;
    // Seven hours later the list is due, and the try fails.
    update(&rig, "no list", 0, false).await;
    assert_eq!(rig.provider.count(), 2);
    // A new try is not due, also not at a start with a list that is not old.
    update(&rig, LIST, 0, false).await;
    assert_eq!(rig.provider.count(), 2);
    rig.settle().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    assert_eq!(rig.model(CHAT, "vendor/free", &headers).await.0, 200);
    // At a start, a list that is older than 6 hours is due.
    update(&rig, LIST, 0, true).await;
    assert_eq!(rig.provider.count(), 4);
}

/// The costs of the profile rows, in the order of the requests.
async fn costs(rig: &Rig, rows: usize) -> Vec<Option<f64>> {
    let text = rig.profile_text(rows).await;
    let rows = text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap());
    rows.map(|row| row["cost_usd"].as_f64()).collect()
}

#[tokio::test]
async fn a_row_of_a_saved_provider_has_the_price_of_its_list() {
    let rig = Rig::start().await;
    update(&rig, LIST, 0, false).await;
    rig.settle().await;
    let beaver = [("x-api-key", rig.beaver.as_str())];
    let client = [("x-api-key", CLIENT_KEY)];
    // 1000 input tokens: the list price, then 0 for each free model.
    for (done, model) in ["claude-opus-5", "claude-sonnet-5", "vendor/free"]
        .iter()
        .enumerate()
    {
        assert_eq!(rig.model(CHAT, model, &beaver).await.0, 200);
        costs(&rig, done + 1).await;
    }
    // A model that is not in the list has the price as before.
    assert_eq!(rig.model(CHAT, "claude-haiku-5", &beaver).await.0, 200);
    costs(&rig, 4).await;
    // The default route never gets a price of the list.
    assert_eq!(rig.model(CHAT, "claude-opus-5", &client).await.0, 200);
    costs(&rig, 5).await;
    assert_eq!(rig.model(CHAT, "vendor/free", &client).await.0, 200);
    let costs = costs(&rig, 6).await;
    let near = |cost: Option<f64>, want: f64| cost.is_some_and(|c| (c - want).abs() < 1e-12);
    for (cost, want) in costs.iter().zip([0.007, 0.0, 0.0, 0.0001, 0.004]) {
        assert!(near(*cost, want), "{costs:?}");
    }
    assert_eq!(costs[5], None);
}
