//! End-to-end: real proxy in front of a fake upstream, both on random local ports.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::post;
use tessovix_beaver::price::Prices;
use tessovix_beaver::profile::{Row, Script, spawn_writer};
use tessovix_beaver::serve::{ServeConfig, router};
use tokio::sync::{mpsc, watch};
use tokio_stream::wrappers::ReceiverStream;

const SSE: [&str; 3] = [
    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":12,\"cache_read_input_tokens\":100,\"output_tokens\":1}}}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"hi\"}}\n\n",
    "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":42}}\n\n",
];

#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<HeaderMap>>>);

async fn upstream_messages(State(seen): State<Seen>, h: HeaderMap, body: Bytes) -> Response {
    seen.0.lock().unwrap().push(h);
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(8);
    let slow = body.windows(4).any(|w| w == b"slow");
    tokio::spawn(async move {
        for c in SSE {
            if tx.send(Ok(Bytes::from(c))).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        while slow && !tx.is_closed() {
            if tx.send(Ok(Bytes::from(": keepalive\n\n"))).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .body(Body::from_stream(ReceiverStream::new(rx)))
        .unwrap()
}

async fn upstream_chat() -> Response {
    Response::builder()
        .status(StatusCode::TOO_MANY_REQUESTS)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"error":{"type":"rate_limit_exceeded","message":"slow down"}}"#,
        ))
        .unwrap()
}

async fn spawn(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

struct Rig {
    proxy: String,
    seen: Seen,
    profile: std::path::PathBuf,
}

async fn rig() -> Rig {
    let seen = Seen::default();
    let up = Router::new()
        .route("/v1/messages", post(upstream_messages))
        .route("/v1/chat/completions", post(upstream_chat))
        .route(
            "/v1/messages/count_tokens",
            post(|| async { r#"{"input_tokens":7}"# }),
        )
        .with_state(seen.clone());
    let up_url = spawn(up).await;
    let profile = std::env::temp_dir().join(format!("beaver-e2e-{}.jsonl", uuid::Uuid::new_v4()));
    let cfg = ServeConfig {
        anthropic_base: up_url.clone(),
        openai_base: up_url,
        salt: "salt".into(),
        prices: Prices::default(),
        rows: spawn_writer(&profile).unwrap(),
        local: watch::channel(None).1,
        providers: watch::channel(Default::default()).1,
        listen_port: 0,
        key_store: None,
    };
    Rig {
        proxy: spawn(router(cfg).unwrap()).await,
        seen,
        profile,
    }
}

async fn rows(path: &std::path::Path, want: usize) -> Vec<Row> {
    for _ in 0..100 {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let rows: Vec<Row> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        if rows.len() >= want {
            return rows;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("expected {want} rows");
}

const REQ: &str = r#"{"model":"claude-sonnet-4","stream":true,"max_tokens":9000,"messages":[{"role":"user","content":"hello"}],"tools":[{"name":"t"}]}"#;

#[tokio::test]
async fn sse_passes_through_with_one_row_and_auth_unchanged() {
    let r = rig().await;
    let resp = reqwest::Client::new()
        .post(format!("{}/v1/messages?beta=true", r.proxy))
        .header("x-api-key", "sk-test-123")
        .header("anthropic-version", "2023-06-01")
        .header("user-agent", "claude-cli/2.0")
        .body(REQ)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let got = resp.bytes().await.unwrap();
    assert_eq!(got, SSE.concat().as_bytes());

    let rows = rows(&r.profile, 1).await;
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.agent, "claude-code");
    assert_eq!(row.status, 200);
    assert!(!row.aborted && row.first_in_session);
    assert_eq!(row.input_tokens, Some(12));
    assert_eq!(row.cache_read_tokens, Some(100));
    assert_eq!(row.output_tokens, Some(42));
    assert!(row.ttft_ms.is_some() && row.cost_usd.is_some());
    let raw = std::fs::read_to_string(&r.profile).unwrap();
    assert!(!raw.contains("sk-test-123") && !raw.contains("hello"));
    // The row has the class and the count of the user text, and the cost with no cache.
    assert_eq!(row.script, Some(Script::Latin));
    assert_eq!(row.script_chars, Some(5));
    assert!(row.uncached_cost_usd.is_some() && row.list_cost_usd.is_none());

    let seen = r.seen.0.lock().unwrap();
    assert_eq!(seen[0].get("x-api-key").unwrap(), "sk-test-123");
    assert_eq!(seen[0].get("accept-encoding").unwrap(), "identity");
}

#[tokio::test]
async fn client_disconnect_mid_stream_writes_aborted_row() {
    let r = rig().await;
    let mut resp = reqwest::Client::new()
        .post(format!("{}/v1/messages", r.proxy))
        .header("anthropic-version", "2023-06-01")
        .body(REQ.replace("hello", "slow"))
        .send()
        .await
        .unwrap();
    assert!(resp.chunk().await.unwrap().is_some());
    drop(resp);
    let rows = rows(&r.profile, 1).await;
    assert!(rows[0].aborted);
    assert!(rows[0].ttft_ms.is_some());
}

#[tokio::test]
async fn upstream_error_is_passed_through_and_recorded() {
    let r = rig().await;
    let resp = reqwest::Client::new()
        .post(format!("{}/v1/chat/completions", r.proxy))
        .header("authorization", "Bearer sk-x")
        .body(r#"{"model":"gpt-5","messages":[{"role":"user","content":"x"}]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 429);
    assert!(resp.text().await.unwrap().contains("slow down"));
    let rows = rows(&r.profile, 1).await;
    assert_eq!(rows[0].status, 429);
    assert_eq!(rows[0].error.as_deref(), Some("rate_limit_exceeded"));
    assert!(!rows[0].aborted);
    assert_eq!(r.seen.0.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn other_paths_pass_through_without_a_row_and_health_is_local() {
    let r = rig().await;
    let c = reqwest::Client::new();
    let resp = c
        .post(format!("{}/v1/messages/count_tokens", r.proxy))
        .header("anthropic-version", "2023-06-01")
        .body(REQ)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), r#"{"input_tokens":7}"#);
    assert_eq!(r.seen.0.lock().unwrap().len(), 0);
    let h = c
        .get(format!("{}/_beaver/health", r.proxy))
        .send()
        .await
        .unwrap();
    assert_eq!(h.status(), 200);
    // A profiled request afterwards proves that count_tokens wrote nothing.
    let _ = c
        .post(format!("{}/v1/chat/completions", r.proxy))
        .body(r#"{"model":"gpt-5"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(rows(&r.profile, 1).await.len(), 1);
}
