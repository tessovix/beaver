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

#[test]
fn the_automatic_update_fails_closed_on_a_bad_settings_file() {
    use crate::settings::SettingsError;
    assert!(auto_from(Ok(None)));
    assert!(auto_from(Ok(Some(Settings::default()))));
    let mut off = Settings::default();
    off.update.auto = false;
    assert!(!auto_from(Ok(Some(off))));
    assert!(!auto_from(Err(SettingsError::TooLarge)));
    assert!(!auto_from(Err(SettingsError::Parse { line: 1, column: 1 })));
    let dir = std::env::temp_dir().join(format!("beaver-auto-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    assert!(auto_from(Settings::read(&file)));
    std::fs::write(&file, "not json").unwrap();
    assert!(!auto_from(Settings::read(&file)));
    std::fs::remove_dir_all(&dir).unwrap();
}
