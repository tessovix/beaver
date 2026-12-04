#![allow(clippy::unwrap_used, reason = "test code")]

use reqwest::Method;
use serde_json::Value;

use crate::ui::harness::{Rig, error_of};

#[tokio::test]
async fn the_route_needs_the_token() {
    let rig = Rig::start().await;
    let response = rig
        .bare(Method::GET, "/api/breakdown")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
}

#[tokio::test]
async fn the_period_has_limits() {
    let rig = Rig::start().await;
    for query in ["days=0", "days=3651", "days=x", "other=1"] {
        let response = rig.get(&format!("/api/breakdown?{query}")).await;
        error_of(response, 400).await;
    }
    assert_eq!(rig.get("/api/breakdown?days=3650").await.status(), 200);
    assert_eq!(rig.get("/api/breakdown").await.status(), 200);
}

#[tokio::test]
async fn the_reply_has_the_parts_and_no_check_without_logs() {
    let rig = Rig::start().await;
    let body: Value = rig.get("/api/breakdown?days=7").await.json().await.unwrap();
    assert_eq!(body["agent"], "claude-code");
    let detail = &body["detail"];
    assert_eq!(detail["large_reads"]["count"], 0);
    assert_eq!(detail["compaction"]["count"], 0);
    assert_eq!(detail["turns"].as_array().unwrap().len(), 5);
    assert!(detail["estimate_check"].is_null());
}
