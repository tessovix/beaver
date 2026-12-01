//! A Claude subscription sign-in goes nowhere: not to the provider, not to the local engine.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use reqwest::Method;
use serde_json::{Value, json};
use tessovix_beaver::price::Prices;
use tessovix_beaver::profile::spawn_writer;
use tessovix_beaver::serve::{LocalBackend, ServeConfig, router};
use tokio::sync::watch;

const TOKEN: &str = "sk-ant-oat01-secretvalue";
const LOCAL_MODEL: &str = "my-local-model";

async fn spawn(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

/// A server that counts each request, on any path.
async fn counter() -> (String, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&hits);
    let app = Router::new().fallback(move || {
        seen.fetch_add(1, Ordering::SeqCst);
        async { "{}" }
    });
    (spawn(app).await, hits)
}

struct Rig {
    proxy: String,
    provider: Arc<AtomicUsize>,
    engine: Arc<AtomicUsize>,
    profile: std::path::PathBuf,
}

/// `anthropic_base` replaces the fake provider as the Anthropic base.
async fn rig(anthropic_base: Option<&str>) -> Rig {
    let (provider_url, provider) = counter().await;
    let (engine_url, engine) = counter().await;
    let profile = std::env::temp_dir().join(format!("beaver-cred-{}.jsonl", uuid::Uuid::new_v4()));
    let cfg = ServeConfig {
        anthropic_base: anthropic_base.unwrap_or(&provider_url).to_owned(),
        openai_base: provider_url,
        salt: "salt".into(),
        prices: Prices::default(),
        rows: spawn_writer(&profile).unwrap(),
        local: watch::channel(Some(LocalBackend::new(&engine_url, LOCAL_MODEL).unwrap())).1,
        providers: watch::channel(Default::default()).1,
        listen_port: 0,
        key_store: None,
    };
    Rig {
        proxy: spawn(router(cfg).unwrap()).await,
        provider,
        engine,
        profile,
    }
}

async fn send(
    proxy: &str,
    (method, path, model): (Method, &str, &str),
    headers: &[(&str, &str)],
) -> (u16, String) {
    let mut req = reqwest::Client::new()
        .request(method, format!("{proxy}{path}"))
        .json(&json!({"model": model, "messages": [{"role": "user", "content": "hi"}]}));
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let resp = req.send().await.unwrap();
    (resp.status().as_u16(), resp.text().await.unwrap())
}

fn assert_refused((status, body): &(u16, String)) {
    assert_eq!(*status, 403);
    let v: Value = serde_json::from_str(body).unwrap();
    assert_eq!(v["error"]["type"], "permission_error");
    let message = v["error"]["message"].as_str().unwrap();
    assert!(message.contains("does not accept a Claude subscription sign-in"));
    assert!(message.contains("Anthropic API key"));
    assert!(message.contains("beaver setup claude-code --remove"));
    assert!(!body.contains("secretvalue") && !body.contains("sk-ant-"));
}

/// Waits for the first profile row, then returns the full file.
async fn profile_text(path: &std::path::Path) -> String {
    for _ in 0..200 {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.ends_with('\n') {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no profile row");
}

#[tokio::test]
async fn refused_request_reaches_no_server_and_leaves_no_token() {
    let r = rig(None).await;
    let bearer = format!("Bearer {TOKEN}");
    let lower = format!("bearer {TOKEN}");
    let version = ("anthropic-version", "2023-06-01");
    let cases = [
        (
            (Method::POST, "/v1/messages", LOCAL_MODEL),
            ("authorization", bearer.as_str()),
        ),
        (
            (Method::POST, "/v1/messages", "claude-x"),
            ("x-api-key", TOKEN),
        ),
        (
            (Method::POST, "/v1/messages/count_tokens", LOCAL_MODEL),
            ("authorization", lower.as_str()),
        ),
        (
            (Method::POST, "/v1/chat/completions", "gpt-x"),
            ("authorization", bearer.as_str()),
        ),
        (
            (Method::POST, "/v1/responses", LOCAL_MODEL),
            ("x-api-key", TOKEN),
        ),
        (
            (Method::GET, "/v1/models", "claude-x"),
            ("authorization", bearer.as_str()),
        ),
    ];
    for (target, credential) in cases {
        assert_refused(&send(&r.proxy, target, &[version, credential]).await);
    }
    assert_eq!(r.provider.load(Ordering::SeqCst), 0);
    assert_eq!(r.engine.load(Ordering::SeqCst), 0);

    // The writer keeps the order, so a row of a refused request would come before this one.
    let allowed = (Method::POST, "/v1/chat/completions", "gpt-allowed");
    let key = ("authorization", "Bearer sk-proj-x");
    assert_eq!(send(&r.proxy, allowed, &[key]).await.0, 200);
    let text = profile_text(&r.profile).await;
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("gpt-allowed"));
    assert!(!text.contains("secretvalue") && !text.contains("sk-ant-"));
}

#[tokio::test]
async fn default_anthropic_base_refuses_an_unknown_bearer() {
    // Each request names the local model, so no request can go to the real API.
    let r = rig(Some("https://api.anthropic.com")).await;
    let target = || (Method::POST, "/v1/messages", LOCAL_MODEL);
    let version = ("anthropic-version", "2023-06-01");
    let unknown = ("authorization", "Bearer secretvalue");
    assert_refused(&send(&r.proxy, target(), &[version, unknown]).await);
    assert_eq!(r.engine.load(Ordering::SeqCst), 0);

    let api_key = ("authorization", "Bearer sk-ant-api03-x");
    assert_eq!(send(&r.proxy, target(), &[version, api_key]).await.0, 200);
    assert_eq!(r.engine.load(Ordering::SeqCst), 1);
    assert_eq!(r.provider.load(Ordering::SeqCst), 0);
}
