//! Tests of the download over HTTP and its fallback. Only loopback listeners are used.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use crate::update::Fetch;
use crate::update::HttpFetch;

const BODY: &[u8] = b"fallback body";

/// A server on a free local port. It answers each request with `status` and `BODY`.
fn serve(status: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request);
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                BODY.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(BODY);
        }
    });
    base
}

/// A local base where nothing listens.
fn closed_base() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

/// The error text with its whole chain of sources.
fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut next = error.source();
    while let Some(source) = next {
        text.push_str(&format!(": {source}"));
        next = source.source();
    }
    text
}

fn fetch(primary: &str, runtime: &tokio::runtime::Runtime) -> HttpFetch {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let _guard = runtime.enter();
    HttpFetch::new(Some(primary), runtime.handle().clone(), deadline).unwrap()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn connection_failure_uses_the_fallback_and_notifies_once() {
    let runtime = runtime();
    let fallback = serve("200 OK");
    let fetch = fetch(&closed_base(), &runtime).with_fallback(fallback);
    for _ in 0..2 {
        let mut text = Vec::new();
        fetch.open("file").unwrap().read_to_end(&mut text).unwrap();
        assert_eq!(text, BODY);
    }
    assert!(fetch.has_notified());
}

#[test]
fn both_hosts_failing_gives_both_errors() {
    let runtime = runtime();
    let fetch = fetch(&closed_base(), &runtime).with_fallback(closed_base());
    let message = chain(&fetch.open("file").err().unwrap());
    assert!(
        message.contains("beaver.tessovix.com") && message.contains("github.com"),
        "{message}"
    );
}

#[test]
fn status_error_does_not_use_the_fallback() {
    let runtime = runtime();
    let fetch = fetch(&serve("404 Not Found"), &runtime).with_fallback(serve("200 OK"));
    let message = chain(&fetch.open("file").err().unwrap());
    assert!(message.contains("404"), "{message}");
    assert!(!fetch.has_notified());
}

#[test]
fn replaced_base_has_no_fallback() {
    let runtime = runtime();
    let fetch = fetch(&closed_base(), &runtime);
    let message = chain(&fetch.open("file").err().unwrap());
    assert!(!message.contains("fallback"), "{message}");
    assert!(!fetch.has_notified());
}
