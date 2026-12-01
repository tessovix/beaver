//! The catalog service is a fake on this machine. A test key pair signs each catalog.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::response::IntoResponse as _;
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};

use crate::catalog::Source;
use crate::catalog::testkit::{Signer, small};
use crate::ui::harness::{Options, Rig, error_of};

const REFRESH: &str = "/api/catalog/refresh";

/// A page with a fake service. The first reply is good. Each later reply has the signature of a
/// different body. Returns the page and the number of requests.
async fn rig() -> (Rig, Arc<AtomicUsize>) {
    let signer = Signer::new();
    let body = small("2026.11.30");
    let signature = signer.sign(&body);
    let wrong = signer.sign(b"other");
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&hits);
    let app = Router::new().fallback(move || {
        let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
        let signature = if first { &signature } else { &wrong };
        let reply = ([("x-catalog-signature", signature.clone())], body.clone());
        async move { reply.into_response() }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    let catalog = Source {
        url: format!("http://127.0.0.1:{port}/v1/latest"),
        key: signer.public(),
    };
    let options = Options {
        catalog: Some(catalog),
        ..Options::default()
    };
    (Rig::with(options).await, hits)
}

async fn ok(response: reqwest::Response) -> Value {
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn refresh(rig: &Rig) -> Value {
    ok(rig.post(REFRESH, &json!({})).await).await
}

#[tokio::test]
async fn a_get_shows_saved_data_and_sends_no_request() {
    let (rig, hits) = rig().await;
    let view = ok(rig.get("/api/catalog").await).await;
    let empty = json!({"version": null, "error": null, "due": true, "providers": []});
    assert_eq!(view, empty);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert!(!rig.home.0.join("data/beaver/catalog.json").exists());
}

#[tokio::test]
async fn a_refresh_shows_the_platforms_of_the_table_one_time_each_minute() {
    let (rig, hits) = rig().await;
    let view = refresh(&rig).await;
    assert_eq!(view["version"], "2026.11.30");
    assert_eq!(view["error"], Value::Null);
    assert_eq!(view["due"], false);
    let providers = view["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 1, "{view}");
    let provider = &providers[0];
    assert_eq!(provider["platform"], "openrouter");
    assert_eq!(provider["base_url"], "https://openrouter.ai/api");
    assert_eq!(provider["messages_auth"], "bearer");
    assert_eq!(provider["training"], "unknown");
    assert_eq!(provider["retention"], Value::Null);
    assert_eq!(provider["models"][0]["id"], "test/one");
    assert_eq!(provider["models"][0]["limits"]["rpm"], 10);
    assert!(rig.home.0.join("data/beaver/catalog.json").exists());
    // A second request in the same minute does not go out.
    assert_eq!(refresh(&rig).await, view);
    assert_eq!(ok(rig.get("/api/catalog").await).await, view);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_failed_try_shows_the_error_and_keeps_the_catalog() {
    let (rig, hits) = rig().await;
    let good = refresh(&rig).await;
    // The last try gets old.
    let path = rig.home.0.join("data/beaver/catalog.json");
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["attempted_ms"] = json!(1);
    std::fs::write(&path, file.to_string()).unwrap();
    assert_eq!(ok(rig.get("/api/catalog").await).await["due"], true);
    let view = refresh(&rig).await;
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(view["error"].as_str().unwrap().contains("signature"));
    assert_eq!(view["providers"], good["providers"]);
    assert_eq!(view["version"], good["version"]);
    assert_eq!(view["due"], false);
}

#[tokio::test]
async fn a_service_that_does_not_reply_is_an_error_of_the_view() {
    // The harness has an address with no server.
    let rig = Rig::start().await;
    let view = refresh(&rig).await;
    assert!(view["error"].is_string(), "{view}");
    assert_eq!(view["providers"], json!([]));
}

#[tokio::test]
async fn a_refused_request_sends_nothing_to_the_service() {
    let (rig, hits) = rig().await;
    let requests = || {
        [
            rig.bare(Method::GET, "/api/catalog"),
            rig.bare(Method::POST, REFRESH).json(&json!({})),
        ]
    };
    for request in requests() {
        let request = request.header(header::ORIGIN, rig.origin());
        error_of(request.send().await.unwrap(), 401).await;
    }
    let host = format!("evil.example:{}", rig.port);
    for request in requests() {
        let request = request
            .header("x-beaver-token", &rig.token)
            .header(header::HOST, &host);
        error_of(request.send().await.unwrap(), 403).await;
    }
    let request = rig
        .bare(Method::POST, REFRESH)
        .header("x-beaver-token", &rig.token)
        .header(header::ORIGIN, "http://evil.example")
        .json(&json!({}));
    error_of(request.send().await.unwrap(), 403).await;
    // The body cannot select a different address.
    let body = json!({"url": "https://evil.example"});
    error_of(rig.post(REFRESH, &body).await, 422).await;
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_saved_provider_of_the_table_shows_its_label() {
    let rig = Rig::start().await;
    for (name, base) in [
        ("a", "https://openrouter.ai/api/v1"),
        ("b", "https://api.mistral.ai"),
        ("c", "https://api.example.com"),
    ] {
        let add = json!({"action": "add_provider", "name": name, "base_url": base});
        ok(rig.post("/api/providers", &add).await).await;
    }
    let view = ok(rig.get("/api/providers").await).await;
    let labels: Vec<&Value> = (0..3).map(|i| &view["providers"][i]["training"]).collect();
    assert_eq!(labels, [&json!("unknown"), &json!("yes"), &Value::Null]);
}

#[tokio::test]
async fn the_page_has_the_section_and_does_not_save_an_account_id_template() {
    let rig = Rig::start().await;
    let page = rig.get("/").await.text().await.unwrap();
    for text in [
        "Suggested free providers",
        "\"Free only\" works only if the model list of the provider shows prices.",
        "/catalog.js",
    ] {
        assert!(page.contains(text), "{text}");
    }
    let script = rig.get("/catalog.js").await.text().await.unwrap();
    assert!(script.contains("Unknown. Treat it as: trains on your data."));
    let script = rig.get("/providers.js").await.text().await.unwrap();
    assert!(script.contains("includes(\"ACCOUNT_ID\")"));
}
