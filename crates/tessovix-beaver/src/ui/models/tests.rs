//! Each provider is a fake on this machine. Each key is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::http::header;
use serde_json::{Value, json};

use crate::ui::harness::{Options, Rig, error_of};

const KEY: &str = "sk-test-0123456789abcdef";
const LIST: &str = r#"{"data":[
    {"id":"a/free","access_tier":"free"},
    {"id":"b/paid","pricing":{"unit":"per_1m_tokens","input":1.5,"output":3}}]}"#;

/// A fake provider. Returns its port and the number of its requests.
async fn provider(reply: &'static str) -> (u16, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&hits);
    let app = Router::new().fallback(move |uri: axum::http::Uri| {
        // The health probe of Beaver is not a request for the list.
        if uri.path() != "/_beaver/health" {
            seen.fetch_add(1, Ordering::SeqCst);
        }
        async move { reply }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (port, hits)
}

async fn ok(response: reqwest::Response) -> Value {
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, 200, "{body}");
    body
}

/// A provider with one key at `port`. Returns its id and the id of the key.
async fn saved(rig: &Rig, port: u16) -> (Value, Value) {
    let base = format!("http://127.0.0.1:{port}");
    let add = json!({"action": "add_provider", "name": "fake", "base_url": base});
    let view = ok(rig.post("/api/providers", &add).await).await;
    let id = view["providers"][0]["id"].clone();
    let add = json!({"action": "add_key", "provider": id, "name": "main", "key": KEY});
    let view = ok(rig.post("/api/providers", &add).await).await;
    (id, view["providers"][0]["keys"][0]["id"].clone())
}

async fn update(rig: &Rig, id: &Value) -> reqwest::Response {
    let body = json!({ "provider": id });
    rig.post("/api/providers/models", &body).await
}

#[tokio::test]
async fn the_page_gets_a_list_and_shows_it_without_a_key() {
    let rig = Rig::start().await;
    let (port, hits) = provider(LIST).await;
    let (id, _) = saved(&rig, port).await;
    let view = ok(rig.get("/api/providers").await).await;
    assert_eq!(view["providers"][0]["models"], Value::Null);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let view = ok(update(&rig, &id).await).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let models = &view["providers"][0]["models"];
    assert_eq!(
        (&models["free"], &models["stale"]),
        (&json!(1), &json!(false))
    );
    assert_eq!(models["error"], Value::Null);
    assert!(models["age_seconds"].as_u64().unwrap() < 60);
    assert_eq!(
        models["list"][1],
        json!({"id": "b/paid", "free": false, "input": 1.5, "output": 3.0,
            "cache_read": null, "cache_write": null})
    );
    assert!(!view.to_string().contains(KEY));
    let file = rig.home.0.join("data/beaver/models.json");
    assert!(!std::fs::read_to_string(file).unwrap().contains(KEY));
}

#[tokio::test]
async fn a_failed_try_shows_its_error_and_a_new_address_has_no_list() {
    let rig = Rig::start().await;
    let (port, _) = provider("SECRET").await;
    let (id, _) = saved(&rig, port).await;
    let view = ok(update(&rig, &id).await).await;
    let models = &view["providers"][0]["models"];
    assert_eq!(models["error"], "the reply is not a model list");
    assert_eq!(models["age_seconds"], Value::Null);
    assert_eq!(models["stale"], true);
    let move_it = json!({"action": "update_provider", "id": id, "name": "fake",
        "base_url": "http://127.0.0.1:1", "messages_auth": "bearer"});
    let view = ok(rig.post("/api/providers", &move_it).await).await;
    assert_eq!(view["providers"][0]["models"], Value::Null);
}

#[tokio::test]
async fn the_saved_key_never_goes_to_the_port_of_the_proxy() {
    let (port, hits) = provider(LIST).await;
    let rig = Rig::with(Options {
        proxy_port: Some(port),
        ..Options::default()
    })
    .await;
    let (id, _) = saved(&rig, port).await;
    let view = ok(update(&rig, &id).await).await;
    let error = &view["providers"][0]["models"]["error"];
    assert!(error.as_str().unwrap().contains("port of the proxy"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_free_only_switch_saves_and_stays_after_a_different_change() {
    let rig = Rig::start().await;
    let (id, key_id) = saved(&rig, 1).await;
    let change = |extra: Value| {
        let mut body = json!({"action": "update_key", "provider": id, "key_id": key_id,
            "name": "main", "enabled": true});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let view = ok(rig.get("/api/providers").await).await;
    assert_eq!(view["providers"][0]["keys"][0]["free_only"], false);
    for (extra, want) in [
        (json!({"free_only": true}), true),
        (json!({}), true),
        (json!({"free_only": false}), false),
    ] {
        let view = ok(rig.post("/api/providers", &change(extra)).await).await;
        assert_eq!(view["providers"][0]["keys"][0]["free_only"], want);
    }
}

#[tokio::test]
async fn an_update_needs_a_provider_with_a_key() {
    let rig = Rig::start().await;
    let message = error_of(update(&rig, &json!("SECRET")).await, 404).await;
    assert!(!message.contains("SECRET"), "{message}");
    let (id, key_id) = saved(&rig, 1).await;
    let off = json!({"action": "update_key", "provider": id, "key_id": key_id,
        "name": "main", "enabled": false});
    ok(rig.post("/api/providers", &off).await).await;
    error_of(update(&rig, &id).await, 400).await;
    assert!(!rig.home.0.join("data/beaver/models.json").exists());
}

async fn get(rig: &Rig, path: &str) -> String {
    let response = rig.bare(reqwest::Method::GET, path).send().await.unwrap();
    assert!(response.headers().contains_key(header::CONTENT_TYPE));
    response.text().await.unwrap()
}

#[tokio::test]
async fn the_page_has_the_script_and_the_note() {
    let rig = Rig::start().await;
    assert!(get(&rig, "/").await.contains("/models.js"));
    let script = get(&rig, "/models.js").await;
    let note = "Beaver refuses other models. The provider decides what it charges.";
    assert!(script.contains(note));
    for word in ["innerHTML", "outerHTML", "insertAdjacentHTML"] {
        assert!(!script.contains(word), "{word}");
        assert!(!get(&rig, "/providers.js").await.contains(word), "{word}");
    }
}
