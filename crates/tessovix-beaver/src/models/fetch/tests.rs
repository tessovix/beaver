//! Each server is a fake on this machine. Each key is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

use super::{FetchError, MAX_REPLY_BYTES, TIMEOUT, Target, fetch};
use crate::providers::Upstream;

const LIST: &str = r#"{"data":[{"id":"m","access_tier":"free"}]}"#;

type Seen = Arc<Mutex<Vec<(String, HeaderMap)>>>;

/// A server that records each request and gives the same reply.
async fn server(reply: fn() -> Response, wait: Duration) -> (u16, Seen) {
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
        // The health probe of Beaver is not a request for the list.
        if uri.path() != "/_beaver/health" {
            log.lock().unwrap().push((uri.to_string(), headers));
        }
        async move {
            tokio::time::sleep(wait).await;
            reply()
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (port, seen)
}

fn target(port: u16) -> Target {
    Target {
        provider: "p".to_owned(),
        upstream: Upstream {
            provider: "p".to_owned(),
            base: format!("http://127.0.0.1:{port}/base"),
            auth: (
                HeaderName::from_static("authorization"),
                HeaderValue::from_static("Bearer sk-invented"),
            ),
            seller: None,
            direct: true,
            local_port: Some(port),
            free_only: false,
            list: None,
            keys: Vec::new(),
        },
    }
}

async fn error_of(reply: fn() -> Response) -> String {
    let (port, _) = server(reply, Duration::ZERO).await;
    let error = fetch(&target(port), &[], TIMEOUT).await.unwrap_err();
    error.to_string()
}

#[tokio::test]
async fn the_request_goes_to_the_models_route_with_the_saved_key() {
    let (port, seen) = server(|| LIST.into_response(), Duration::ZERO).await;
    let models = fetch(&target(port), &[1], TIMEOUT).await.unwrap();
    assert!(models["m"].free);
    let seen = seen.lock().unwrap();
    let (path, headers) = &seen[0];
    assert_eq!(path, "/base/v1/models");
    assert_eq!(headers[header::AUTHORIZATION], "Bearer sk-invented");
    assert_eq!(headers[header::ACCEPT_ENCODING], "identity");
}

#[tokio::test]
async fn nothing_goes_to_the_port_of_the_proxy() {
    let (port, seen) = server(|| LIST.into_response(), Duration::ZERO).await;
    let error = fetch(&target(port), &[1, port], TIMEOUT).await;
    assert!(matches!(error, Err(FetchError::OwnAddress)));
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nothing_goes_to_a_proxy_on_a_port_that_the_list_does_not_have() {
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    // This fake answers like the health route of a Beaver proxy.
    let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
        log.lock().unwrap().push((uri.to_string(), headers));
        async { "ok" }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    let error = fetch(&target(port), &[], TIMEOUT).await;
    assert!(matches!(error, Err(FetchError::OwnAddress)));
    let seen = seen.lock().unwrap();
    assert!(
        seen.iter()
            .all(|(_, h)| !h.contains_key(header::AUTHORIZATION))
    );
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let (other, seen) = server(|| LIST.into_response(), Duration::ZERO).await;
    // The location is another server, which must get nothing.
    let to = format!("http://127.0.0.1:{other}/steal");
    let app = Router::new().fallback(move || {
        let to = to.clone();
        async move { (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, to)]) }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    let error = fetch(&target(port), &[], TIMEOUT).await;
    assert!(matches!(error, Err(FetchError::Redirect)));
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_bad_reply_gives_a_message_with_no_text_of_the_provider() {
    let error = error_of(|| (StatusCode::UNAUTHORIZED, "SECRET sk-invented").into_response());
    assert_eq!(error.await, "the provider replied with status 401");
    let error = error_of(|| "SECRET sk-invented".into_response()).await;
    assert_eq!(error, "the reply is not a model list");
    let large = || {
        let mut body = LIST.to_owned();
        body.push_str(&" ".repeat(MAX_REPLY_BYTES));
        body.into_response()
    };
    assert_eq!(error_of(large).await, "the reply is larger than 8 MiB");
}

#[tokio::test]
async fn a_slow_or_absent_provider_gives_an_error() {
    assert_eq!(TIMEOUT, Duration::from_secs(30));
    let (port, _) = server(|| LIST.into_response(), Duration::from_secs(60)).await;
    let error = fetch(&target(port), &[], Duration::from_millis(100)).await;
    assert!(matches!(error, Err(FetchError::Timeout)));
    // Port 1 of this machine has no server.
    let error = fetch(&target(1), &[], TIMEOUT).await;
    assert!(matches!(error, Err(FetchError::Unreachable)));
}
