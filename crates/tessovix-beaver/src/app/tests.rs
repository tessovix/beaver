use axum::Router;
use axum::routing::get;

use super::*;

async fn occupy(app: Router) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    port
}

#[tokio::test]
async fn a_free_port_is_taken() {
    let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = first.local_addr().unwrap().port();
    drop(first);
    assert!(matches!(
        claim(port, &Place::Native).await.unwrap(),
        Port::Free(_)
    ));
}

#[tokio::test]
async fn a_port_with_a_beaver_proxy_is_not_an_error() {
    let health = Router::new().route("/_beaver/health", get(|| async { "ok" }));
    let port = occupy(health).await;
    assert!(matches!(
        claim(port, &Place::Native).await.unwrap(),
        Port::Beaver
    ));
}

#[tokio::test]
async fn a_port_with_a_different_server_is_an_error() {
    let port = occupy(Router::new()).await;
    let error = claim(port, &Place::Native).await.unwrap_err().to_string();
    assert!(error.contains(&port.to_string()), "{error}");
}

#[test]
fn a_port_flag_wins_without_a_read_of_the_variable() {
    let over = port_override(Some(5001), PROXY_PORT_VAR).unwrap().unwrap();
    assert_eq!(over.port, 5001);
}

#[test]
fn a_given_url_needs_no_settings() {
    let url = setup_url(Some("http://h:1".to_owned())).unwrap();
    assert_eq!(url, "http://h:1");
}

#[test]
fn one_local_value_alone_is_an_error() {
    assert!(local_source(Some("http://h".to_owned()), None).is_err());
    assert!(local_source(None, Some("m".to_owned())).is_err());
    let fixed = local_source(Some("http://h".to_owned()), Some("m".to_owned())).unwrap();
    assert!(matches!(fixed, LocalSource::Fixed(Some(_))));
}
