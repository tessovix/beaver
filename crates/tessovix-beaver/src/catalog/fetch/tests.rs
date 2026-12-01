//! Each server is a fake on this machine.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

use super::{TIMEOUT, fetch};
use crate::catalog::{FetchError, MAX_BODY_BYTES};

type Seen = Arc<Mutex<Vec<(String, HeaderMap)>>>;

/// A server that records each request and gives the same reply.
async fn server(reply: fn() -> Response, wait: Duration) -> (String, Seen) {
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
        log.lock().unwrap().push((uri.to_string(), headers));
        async move {
            tokio::time::sleep(wait).await;
            reply()
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (format!("http://127.0.0.1:{port}/v1/latest"), seen)
}

async fn error_of(reply: fn() -> Response) -> FetchError {
    let (url, _) = server(reply, Duration::ZERO).await;
    fetch(&url, TIMEOUT).await.unwrap_err()
}

#[tokio::test]
async fn one_request_with_no_credential_gives_the_body_and_the_signature() {
    let reply = || ([("x-catalog-signature", "c2ln")], "BODY").into_response();
    let (url, seen) = server(reply, Duration::ZERO).await;
    let found = fetch(&url, TIMEOUT).await.unwrap();
    assert_eq!(found.body, b"BODY");
    assert_eq!(found.signature.as_deref(), Some("c2ln"));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (uri, headers) = &seen[0];
    assert_eq!(uri, "/v1/latest");
    assert_eq!(headers[header::USER_AGENT], "beaver");
    assert_eq!(headers[header::ACCEPT_ENCODING], "identity");
    for name in ["authorization", "x-api-key", "cookie", "referer"] {
        assert!(!headers.contains_key(name), "{name}");
    }
}

#[tokio::test]
async fn a_missing_or_double_signature_header_gives_no_signature() {
    let none = || "BODY".into_response();
    let double = || {
        let mut response = "BODY".into_response();
        for value in ["a", "b"] {
            let value = value.parse().unwrap();
            response.headers_mut().append("x-catalog-signature", value);
        }
        response
    };
    for reply in [none as fn() -> Response, double] {
        let (url, _) = server(reply, Duration::ZERO).await;
        assert_eq!(fetch(&url, TIMEOUT).await.unwrap().signature, None);
    }
}

#[tokio::test]
async fn a_redirect_is_refused_and_not_followed() {
    let reply = || {
        let to = [(header::LOCATION, "/other")];
        (StatusCode::FOUND, to).into_response()
    };
    let (url, seen) = server(reply, Duration::ZERO).await;
    let error = fetch(&url, TIMEOUT).await.unwrap_err();
    assert_eq!(error, FetchError::Redirect);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_bad_status_a_large_body_and_a_slow_reply_give_errors() {
    let status = || StatusCode::SERVICE_UNAVAILABLE.into_response();
    assert_eq!(error_of(status).await, FetchError::Status(503));
    let large = || vec![b' '; MAX_BODY_BYTES + 1].into_response();
    assert_eq!(error_of(large).await, FetchError::TooLarge);
    let full = || vec![b' '; MAX_BODY_BYTES].into_response();
    let (url, _) = server(full, Duration::ZERO).await;
    assert_eq!(
        fetch(&url, TIMEOUT).await.unwrap().body.len(),
        MAX_BODY_BYTES
    );
    let (url, _) = server(status, Duration::from_secs(5)).await;
    let error = fetch(&url, Duration::from_millis(100)).await.unwrap_err();
    assert_eq!(error, FetchError::Timeout);
}
