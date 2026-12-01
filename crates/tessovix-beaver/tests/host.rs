//! The proxy accepts only a local host name on a loopback listener and in a container. Each test
//! uses a real listener, and checks that a refused request does not reach the provider.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use reqwest::{Client, Method, header};
use serde_json::Value;
use tessovix_beaver::price::Prices;
use tessovix_beaver::serve::{ServeConfig, router, run_on};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};

const PATHS: [(&str, &str); 5] = [
    ("POST", "/v1/messages"),
    ("POST", "/v1/chat/completions"),
    // The fallback route, a wrong method, and the health route.
    ("GET", "/v1/models"),
    ("GET", "/v1/messages"),
    ("GET", "/_beaver/health"),
];

struct Rig {
    port: u16,
    provider: Arc<AtomicUsize>,
}

/// A proxy on a loopback listener, in front of a provider that counts its requests.
async fn rig(container: bool) -> Rig {
    let provider = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&provider);
    let upstream = Router::new().fallback(move || {
        count.fetch_add(1, Ordering::SeqCst);
        async { "{}" }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, upstream).await });
    let (rows, mut sink) = mpsc::channel(64);
    tokio::spawn(async move { while sink.recv().await.is_some() {} });
    let app = router(ServeConfig {
        anthropic_base: base.clone(),
        openai_base: base,
        salt: "salt".into(),
        prices: Prices::default(),
        rows,
        local: watch::channel(None).1,
        providers: watch::channel(Default::default()).1,
        listen_port: 0,
        key_store: None,
    })
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(run_on(listener, app, container));
    Rig { port, provider }
}

impl Rig {
    fn count(&self) -> usize {
        self.provider.load(Ordering::SeqCst)
    }

    async fn send(&self, method: &str, path: &str, host: &str) -> (u16, String) {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let response = Client::new()
            .request(method, url)
            .header(header::HOST, host)
            .body(r#"{"model":"m"}"#)
            .send()
            .await
            .unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }

    /// Sends the exact text and returns the status line of the reply.
    async fn raw(&self, request: &str) -> String {
        let address = SocketAddr::from(([127, 0, 0, 1], self.port));
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut reply = Vec::new();
        let mut buffer = [0; 1024];
        while !reply.windows(2).any(|w| w == b"\r\n") {
            let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buffer));
            let count = read.await.unwrap().unwrap();
            assert!(count > 0, "no reply to {request}");
            reply.extend_from_slice(&buffer[..count]);
        }
        let text = String::from_utf8_lossy(&reply);
        text.lines().next().unwrap_or_default().to_owned()
    }
}

#[tokio::test]
async fn a_foreign_host_is_refused_and_nothing_reaches_the_provider() {
    for container in [false, true] {
        let rig = rig(container).await;
        let foreign = format!("evil.example:{}", rig.port);
        for (method, path) in PATHS {
            let (status, text) = rig.send(method, path, &foreign).await;
            assert_eq!(status, 403, "{container} {method} {path}");
            let body: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(body["error"]["type"], "permission_error");
        }
        assert_eq!(rig.count(), 0, "{container}");
        for host in ["127.0.0.1:1", "LOCALHOST", "[::1]:4000"] {
            let (status, _) = rig.send("POST", "/v1/messages", host).await;
            assert_eq!(status, 200, "{container} {host}");
        }
        assert_eq!(rig.count(), 3);
    }
}

#[tokio::test]
async fn a_request_with_no_host_two_hosts_or_a_foreign_target_is_refused() {
    let rig = rig(false).await;
    let local = format!("127.0.0.1:{}", rig.port);
    for request in [
        "GET /v1/models HTTP/1.0\r\n\r\n".to_owned(),
        "GET /v1/models HTTP/1.1\r\nConnection: close\r\n\r\n".to_owned(),
        format!("GET /v1/models HTTP/1.1\r\nHost: {local}\r\nHost: {local}\r\n\r\n"),
        format!("GET /v1/models HTTP/1.1\r\nHost: {local}\r\nHost: evil.example\r\n\r\n"),
        format!("GET http://evil.example/v1/models HTTP/1.1\r\nHost: {local}\r\n\r\n"),
        format!("GET http://{local}/v1/models HTTP/1.1\r\nHost: evil.example\r\n\r\n"),
    ] {
        let status = rig.raw(&request).await;
        // The HTTP library can refuse a request before the check sees it.
        assert!(
            status.contains(" 403 ") || status.contains(" 400 "),
            "{request}: {status}"
        );
    }
    assert_eq!(rig.count(), 0);
    let full = format!("GET http://{local}/v1/models HTTP/1.1\r\nHost: {local}\r\n\r\n");
    assert!(rig.raw(&full).await.contains(" 200 "));
    assert_eq!(rig.count(), 1);
}

#[tokio::test]
async fn http_2_uses_the_authority_of_the_request() {
    let rig = rig(false).await;
    let address = SocketAddr::from(([127, 0, 0, 1], rig.port));
    let client = Client::builder()
        .no_proxy()
        .http2_prior_knowledge()
        .resolve("evil.example", address)
        .build()
        .unwrap();
    let foreign = format!("http://evil.example:{}/v1/models", rig.port);
    let response = client.get(foreign).send().await.unwrap();
    assert_eq!(response.version(), reqwest::Version::HTTP_2);
    assert_eq!(response.status(), 403);
    assert_eq!(rig.count(), 0);
    let local = format!("http://127.0.0.1:{}/v1/models", rig.port);
    assert_eq!(client.get(local).send().await.unwrap().status(), 200);
    assert_eq!(rig.count(), 1);
}
