#![allow(clippy::unwrap_used, reason = "test code")]

use reqwest::Method;
use serde_json::{Value, json};

use crate::settings::Settings;
use crate::telemetry::{Answer, QUESTION_VERSION};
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

fn set_answer(rig: &Rig, answer: Answer, version: u32) {
    let mut settings = Settings::load(&rig.settings_file()).unwrap();
    settings.telemetry.answer = answer;
    settings.telemetry.question_version = version;
    settings.save(&rig.settings_file()).unwrap();
}

#[tokio::test]
async fn the_route_shows_the_next_payload_and_that_nobody_answered() {
    let rig = Rig::start().await;
    let body: Value = rig.get("/api/telemetry").await.json().await.unwrap();
    assert_eq!(body["enabled"], false);
    assert_eq!(body["answer"], "unset");
    assert_eq!(body["question_due"], true);
    assert_eq!(
        body["send_note"],
        "The next report goes to beaver-report.tessovix.com, only after you answer yes."
    );
    assert_eq!(body["payload"]["agent"], "claude-code");
    assert!(body["summary"].as_str().unwrap().contains("anonymous"));
}

#[tokio::test]
async fn the_route_shows_each_state_of_the_answer() {
    let rig = Rig::start().await;
    for (answer, version, enabled, due) in [
        (Answer::Yes, QUESTION_VERSION, true, false),
        (Answer::No, QUESTION_VERSION, false, false),
        (Answer::No, QUESTION_VERSION - 1, false, true),
    ] {
        set_answer(&rig, answer, version);
        let body: Value = rig.get("/api/telemetry").await.json().await.unwrap();
        assert_eq!(body["enabled"], enabled);
        assert_eq!(body["question_due"], due);
    }
}

#[tokio::test]
async fn a_post_saves_the_answer_for_the_current_question() {
    let rig = Rig::start().await;
    let reply = rig.post("/api/telemetry", &json!({"answer": "no"})).await;
    assert_eq!(reply.status(), 200);
    let saved = Settings::load(&rig.settings_file()).unwrap();
    assert_eq!(saved.telemetry.answer, Answer::No);
    assert_eq!(saved.telemetry.question_version, QUESTION_VERSION);
    let reply: Value = rig
        .post("/api/telemetry", &json!({"answer": "yes"}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(reply["enabled"], true);
    assert_eq!(
        Settings::load(&rig.settings_file())
            .unwrap()
            .telemetry
            .answer,
        Answer::Yes
    );
}

#[tokio::test]
async fn a_post_needs_the_token_and_the_origin_and_a_real_answer() {
    let rig = Rig::start().await;
    let before = std::fs::read_to_string(rig.settings_file()).unwrap();
    let body = json!({"answer": "yes"});
    let no_token = rig
        .bare(Method::POST, "/api/telemetry")
        .header("origin", rig.origin())
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(no_token.status(), 401);
    let wrong_origin = rig
        .bare(Method::POST, "/api/telemetry")
        .header("x-beaver-token", &rig.token)
        .header("origin", "http://evil.example")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_origin.status(), 403);
    for (bad, status) in [
        (json!({"answer": "unset"}), 400),
        (json!({"answer": "maybe"}), 422),
        (json!({"answer": "yes", "extra": 1}), 422),
        (json!({}), 422),
    ] {
        let reply = rig.post("/api/telemetry", &bad).await;
        assert_eq!(reply.status(), status, "{bad}");
    }
    assert_eq!(
        std::fs::read_to_string(rig.settings_file()).unwrap(),
        before
    );
}
