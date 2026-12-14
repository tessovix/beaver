use axum::Router;
use axum::routing::get;
use tokio::net::TcpListener;

use super::*;

async fn server(reply: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route(HEALTH_PATH, get(move || async move { reply }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    port
}

#[tokio::test]
async fn only_the_reply_of_a_beaver_proxy_counts() {
    assert!(healthy(server("ok").await).await);
    assert!(!healthy(server("okay").await).await);
    assert!(!healthy(server("").await).await);
}

#[tokio::test]
async fn a_port_with_no_server_or_no_health_route_is_not_healthy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, Router::new()).await });
    assert!(!healthy(port).await);
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    assert!(!healthy(port).await);
}

#[tokio::test]
async fn a_beaver_proxy_on_any_local_port_is_found_and_other_hosts_are_not() {
    let port = server("ok").await;
    let local = |base: String, port: Option<u16>| Upstream {
        provider: "p".to_owned(),
        base,
        auth: (
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Bearer sk-invented"),
        ),
        seller: None,
        direct: true,
        local_port: port,
        free_only: false,
        list: None,
        keys: Vec::new(),
    };
    assert!(is_local_beaver(&local(format!("http://localhost:{port}"), Some(port))).await);
    let other = server("not beaver").await;
    assert!(!is_local_beaver(&local(format!("http://127.0.0.1:{other}"), Some(other))).await);
    // A remote address is never probed.
    assert!(!is_local_beaver(&local("https://api.example.com".to_owned(), None)).await);
}
