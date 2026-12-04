#![allow(clippy::unwrap_used, reason = "test code")]

use reqwest::Method;
use serde_json::{Value, json};

use crate::ui::harness::{Rig, error_of};

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn write_data(rig: &Rig, name: &str, lines: &[Value]) {
    let dir = rig.home.0.join("data/beaver");
    std::fs::create_dir_all(&dir).unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(dir.join(name), text).unwrap();
}

#[tokio::test]
async fn the_route_needs_the_token() {
    let rig = Rig::start().await;
    let response = rig.bare(Method::GET, "/api/money").send().await.unwrap();
    assert_eq!(response.status(), 401);
}

#[tokio::test]
async fn the_period_has_limits() {
    let rig = Rig::start().await;
    for query in ["days=0", "days=3651", "days=x", "other=1"] {
        let response = rig.get(&format!("/api/money?{query}")).await;
        error_of(response, 400).await;
    }
    assert_eq!(rig.get("/api/money?days=3650").await.status(), 200);
    assert_eq!(rig.get("/api/money").await.status(), 200);
}

#[tokio::test]
async fn the_report_reads_the_profile_and_the_delegation_records() {
    let rig = Rig::start().await;
    let now = now_ms();
    write_data(
        &rig,
        "profile.jsonl",
        &[json!({
            "ts": now, "model": "claude-sonnet-4", "status": 200, "route": "frontier",
            "cost_usd": 1.5, "uncached_cost_usd": 2.0, "input_tokens": 10
        })],
    );
    write_data(
        &rig,
        "delegations.jsonl",
        &[json!({"time_ms": now, "status": "ok", "cost_usd": 0.25})],
    );
    let body: Value = rig.get("/api/money?days=7").await.json().await.unwrap();
    assert_eq!(body["proxy"]["requests"], 1);
    assert_eq!(body["proxy"]["cost_usd"], 1.5);
    assert_eq!(body["delegation"]["cost_usd"], 0.25);
    assert_eq!(body["saved"][0]["source"], "prompt_cache");
    assert_eq!(body["saved"][0]["usd"], 0.5);
    assert_eq!(body["saved"][4]["note"], "unknown. No saver exists.");
    assert!(body["reference_models"].as_array().unwrap().len() > 5);
}

#[tokio::test]
async fn the_money_values_of_the_settings_change_the_report() {
    let rig = Rig::start().await;
    let mut settings: Value = rig.get("/api/settings").await.json().await.unwrap();
    let mut saved = settings["settings"].take();
    saved["money"] = json!({"reference_model": "sonnet", "monthly_fee_usd": 30.0});
    assert_eq!(rig.post("/api/settings", &saved).await.status(), 200);
    let body: Value = rig.get("/api/money").await.json().await.unwrap();
    assert_eq!(body["reference_model"], "sonnet");
    assert_eq!(body["monthly_fee_usd"], 30.0);
    // The settings file has no source of agent logs here, so the value is unknown.
    assert_eq!(body["saved"][3]["source"], "subscription");
}

#[tokio::test]
async fn bad_money_values_are_not_saved() {
    let rig = Rig::start().await;
    let mut settings: Value = rig.get("/api/settings").await.json().await.unwrap();
    let saved = settings["settings"].take();
    for money in [
        json!({"reference_model": "not-a-row", "monthly_fee_usd": null}),
        json!({"reference_model": null, "monthly_fee_usd": -1}),
        json!({"reference_model": null, "monthly_fee_usd": 1e9}),
    ] {
        let mut body = saved.clone();
        body["money"] = money;
        error_of(rig.post("/api/settings", &body).await, 400).await;
    }
}
