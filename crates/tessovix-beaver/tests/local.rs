//! A request that names the local model goes to the user's engine, and no key goes with it.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::routing::post;
use tessovix_beaver::price::Prices;
use tessovix_beaver::profile::{Row, spawn_writer};
use tessovix_beaver::serve::{LocalBackend, ServeConfig, router};
use tokio::sync::watch;

type Seen = Arc<Mutex<Vec<(HeaderMap, Bytes, String)>>>;

/// The routes of an engine, each with a model name in the body.
const ENGINE_PATHS: [&str; 5] = [
    "/v1/chat/completions",
    "/v1/messages",
    "/v1/messages/count_tokens",
    "/v1/responses",
    "/v1/responses/input_tokens",
];

async fn answer(
    State(seen): State<Seen>,
    uri: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ([(header::HeaderName, &'static str); 1], &'static str) {
    let path = uri.path().to_owned();
    seen.lock().unwrap().push((h, body, path));
    (
        [(header::CONTENT_TYPE, "application/json")],
        r#"{"usage":{"prompt_tokens":5,"completion_tokens":2}}"#,
    )
}

async fn spawn(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

async fn upstream() -> (String, Seen) {
    let seen = Seen::default();
    let app = ENGINE_PATHS
        .iter()
        .fold(Router::new(), |app, path| app.route(path, post(answer)))
        .with_state(seen.clone());
    (spawn(app).await, seen)
}

struct Rig {
    proxy: String,
    frontier: Seen,
    profile: std::path::PathBuf,
    /// Changes the local model while the proxy runs.
    local: watch::Sender<Option<LocalBackend>>,
}

async fn rig(local_url: String) -> Rig {
    let (frontier_url, frontier) = upstream().await;
    let profile = std::env::temp_dir().join(format!("beaver-local-{}.jsonl", uuid::Uuid::new_v4()));
    let backend = LocalBackend::new(&local_url, "my-local-model").unwrap();
    let (sender, receiver) = watch::channel(Some(backend));
    let cfg = ServeConfig {
        anthropic_base: frontier_url.clone(),
        openai_base: frontier_url,
        salt: "salt".into(),
        prices: Prices::default(),
        rows: spawn_writer(&profile).unwrap(),
        local: receiver,
        providers: watch::channel(Default::default()).1,
        listen_port: 0,
        key_store: None,
    };
    Rig {
        proxy: spawn(router(cfg).unwrap()).await,
        frontier,
        profile,
        local: sender,
    }
}

async fn chat(proxy: &str, model: &str) -> reqwest::Response {
    call(proxy, "/v1/chat/completions", model).await
}

async fn call(proxy: &str, path: &str, model: &str) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{proxy}{path}?x=1"))
        .bearer_auth("secret-provider-key")
        .header("x-api-key", "secret-provider-key")
        .header("cookie", "session=secret")
        .json(&serde_json::json!({"model": model, "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .unwrap()
}

async fn first_row(path: &std::path::Path) -> Row {
    for _ in 0..200 {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if let Some(row) = text.lines().find_map(|l| serde_json::from_str(l).ok()) {
            return row;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no profile row");
}

#[tokio::test]
async fn local_model_goes_to_the_local_engine_without_any_key() {
    let (local_url, local) = upstream().await;
    let r = rig(local_url).await;
    let resp = chat(&r.proxy, "my-local-model").await;
    assert_eq!(resp.status(), StatusCode::OK);
    resp.bytes().await.unwrap();
    assert!(r.frontier.lock().unwrap().is_empty());
    {
        let seen = local.lock().unwrap();
        let (headers, body, _) = &seen[0];
        for name in ["authorization", "x-api-key", "cookie"] {
            assert!(!headers.contains_key(name), "{name}");
        }
        assert_eq!(headers["content-type"], "application/json");
        assert!(String::from_utf8_lossy(body).contains("my-local-model"));
    }
    let row = first_row(&r.profile).await;
    assert_eq!(
        (row.route.as_str(), row.route_reason.as_str()),
        ("local", "local_model")
    );
    assert_eq!(row.cost_usd, Some(0.0));
}

#[tokio::test]
async fn another_model_still_goes_to_the_provider_with_its_key() {
    let (local_url, local) = upstream().await;
    let r = rig(local_url).await;
    chat(&r.proxy, "gpt-x").await.bytes().await.unwrap();
    assert!(local.lock().unwrap().is_empty());
    assert_eq!(
        r.frontier.lock().unwrap()[0].0["authorization"],
        "Bearer secret-provider-key"
    );
    assert_eq!(first_row(&r.profile).await.route, "frontier");
}

#[tokio::test]
async fn a_dead_local_engine_gives_502_and_sends_nothing_to_the_provider() {
    let r = rig("http://127.0.0.1:1".into()).await;
    let resp = chat(&r.proxy, "my-local-model").await;
    assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
    assert!(
        resp.text()
            .await
            .unwrap()
            .contains("local engine unreachable")
    );
    assert!(r.frontier.lock().unwrap().is_empty());
}

#[tokio::test]
async fn each_api_of_the_local_model_stays_on_the_engine() {
    let (local_url, local) = upstream().await;
    let r = rig(local_url).await;
    for path in ENGINE_PATHS {
        let resp = call(&r.proxy, path, "my-local-model").await;
        assert_eq!(resp.status(), StatusCode::OK, "{path}");
        resp.bytes().await.unwrap();
    }
    assert!(r.frontier.lock().unwrap().is_empty());
    let seen = local.lock().unwrap();
    let paths: Vec<&str> = seen.iter().map(|(_, _, path)| path.as_str()).collect();
    assert_eq!(paths, ENGINE_PATHS);
    for (headers, _, path) in seen.iter() {
        for name in ["authorization", "x-api-key", "cookie"] {
            assert!(!headers.contains_key(name), "{path} {name}");
        }
    }
}

#[tokio::test]
async fn each_api_of_another_model_goes_to_the_provider() {
    let (local_url, local) = upstream().await;
    let r = rig(local_url).await;
    for path in ENGINE_PATHS {
        call(&r.proxy, path, "claude-x")
            .await
            .bytes()
            .await
            .unwrap();
    }
    assert!(local.lock().unwrap().is_empty());
    assert_eq!(r.frontier.lock().unwrap().len(), ENGINE_PATHS.len());
}

#[tokio::test]
async fn a_dead_local_engine_keeps_a_token_count_on_the_machine() {
    let r = rig("http://127.0.0.1:1".into()).await;
    let resp = call(&r.proxy, "/v1/messages/count_tokens", "my-local-model").await;
    assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
    assert!(r.frontier.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_changed_local_value_applies_without_a_restart() {
    let (first_url, first) = upstream().await;
    let (second_url, second) = upstream().await;
    let r = rig(first_url).await;
    let send = |model: &'static str| async {
        let response = chat(&r.proxy, model).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.bytes().await.unwrap();
    };
    send("my-local-model").await;
    let backend = LocalBackend::new(&second_url, "other-model").unwrap();
    r.local.send(Some(backend)).unwrap();
    send("other-model").await;
    send("my-local-model").await;
    r.local.send(None).unwrap();
    send("other-model").await;
    assert_eq!(first.lock().unwrap().len(), 1);
    assert_eq!(second.lock().unwrap().len(), 1);
    assert_eq!(r.frontier.lock().unwrap().len(), 2);
}

#[test]
fn local_backend_needs_an_http_address_and_a_name() {
    for (url, model) in [
        ("127.0.0.1:8081", "m"),
        ("file:///x", "m"),
        ("http://h", " "),
        ("", "m"),
    ] {
        assert!(LocalBackend::new(url, model).is_err(), "{url} {model}");
    }
}
