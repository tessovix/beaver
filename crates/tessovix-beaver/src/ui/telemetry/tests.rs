#![allow(clippy::unwrap_used, reason = "test code")]

use reqwest::Method;
use serde_json::Value;

use crate::settings::Settings;
use crate::ui::harness::Rig;

#[tokio::test]
async fn the_route_needs_the_token() {
    let rig = Rig::start().await;
    let response = rig
        .bare(Method::GET, "/api/telemetry")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
}

#[tokio::test]
async fn the_route_shows_the_next_payload() {
    let rig = Rig::start().await;
    let body: Value = rig.get("/api/telemetry").await.json().await.unwrap();
    assert_eq!(body["enabled"], true);
    assert_eq!(body["send_note"], "Nothing is sent: no server is set.");
    assert_eq!(body["payload"]["agent"], "claude-code");
    assert!(body["summary"].as_str().unwrap().contains("anonymous"));
}

#[tokio::test]
async fn the_route_shows_that_the_setting_is_off() {
    let rig = Rig::start().await;
    let mut settings = Settings::load(&rig.settings_file()).unwrap();
    settings.telemetry.enabled = false;
    settings.save(&rig.settings_file()).unwrap();
    let body: Value = rig.get("/api/telemetry").await.json().await.unwrap();
    assert_eq!(body["enabled"], false);
    assert_eq!(body["reason"], "the setting telemetry.enabled is false");
}
