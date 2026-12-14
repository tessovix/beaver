use axum::Router;
use axum::routing::get;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::ports::{Override, Source};
use crate::ui::harness::{Options, Rig, error_of, free_port};

async fn ok(response: reqwest::Response) -> Value {
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, 200, "{body}");
    body
}

async fn proxy_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route("/_beaver/health", get(|| async { "ok" }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    port
}

fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// The money values of a new settings file.
fn no_money() -> Value {
    json!({"reference_model": null, "monthly_fee_usd": null})
}

/// The proxy part of a reply when no override applies.
fn proxy(port: u16, state: &str, restart: bool) -> Value {
    json!({"url": url(port), "state": state, "restart_needed": restart, "override": null})
}

#[tokio::test]
async fn get_shows_the_settings_and_a_stopped_proxy() {
    let rig = Rig::start().await;
    let view = ok(rig.get("/api/settings").await).await;
    assert_eq!(
        view["settings"],
        json!({"port": rig.proxy_port, "ui_port": rig.port, "local": null, "money": no_money(), "update": {"auto": true}, "telemetry": {"answer": "unset", "question_version": 0}, "nudge": {"enabled": true}, "saver": {"effort": "shadow", "route": "shadow"}})
    );
    assert_eq!(
        view["ui"],
        json!({"port": rig.port, "restart_needed": false, "override": null})
    );
    assert_eq!(view["path"], rig.settings_file().to_str().unwrap());
    assert_eq!(view["autostart"], false);
    assert_eq!(view["container"], false);
    assert_eq!(view["proxy"], proxy(rig.proxy_port, "stopped", false));
}

#[tokio::test]
async fn post_saves_the_settings() {
    let rig = Rig::start().await;
    let port = free_port().await;
    let local = json!({"url": "http://127.0.0.1:8081", "model": "m"});
    let new = json!({"port": port, "ui_port": 5999, "local": local, "money": no_money(), "update": {"auto": true}, "telemetry": {"answer": "unset", "question_version": 0}, "nudge": {"enabled": true}, "saver": {"effort": "shadow", "route": "shadow"}});
    let view = ok(rig.post("/api/settings", &new).await).await;
    assert_eq!(view["settings"], new);
    // The page keeps its port until a restart.
    assert_eq!(
        view["ui"],
        json!({"port": rig.port, "restart_needed": true, "override": null})
    );
    let file = std::fs::read_to_string(rig.settings_file()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&file).unwrap(), new);
    let list = ok(rig.get("/api/agents").await).await;
    assert_eq!(list["url"], url(port));
}

#[tokio::test]
async fn post_refuses_settings_that_are_not_valid() {
    let rig = Rig::start().await;
    let before = std::fs::read_to_string(rig.settings_file()).unwrap();
    for (body, status) in [
        (json!({"port": 1023}), 400),
        (json!({"port": 5000, "ui_port": 5000}), 400),
        (json!({"port": 4001}), 400),
        (json!({"port": 5000, "ui_port": 1023}), 400),
        (json!({"port": 5000, "ui_port": 70000}), 422),
        (json!({"port": 70000}), 422),
        (json!({"local": null}), 422),
        (json!({"port": 5000, "other": 1}), 422),
        (
            json!({"port": 5000, "local": {"url": "ftp://h", "model": "m"}}),
            400,
        ),
        (
            json!({"port": 5000, "local": {"url": "http://h", "model": ""}}),
            400,
        ),
        (
            json!({"port": 5000, "local": {"url": "http://h", "model": "m".repeat(201)}}),
            400,
        ),
    ] {
        error_of(rig.post("/api/settings", &body).await, status).await;
    }
    assert_eq!(
        std::fs::read_to_string(rig.settings_file()).unwrap(),
        before
    );
}

#[tokio::test]
async fn an_invalid_file_gives_a_clear_error_and_post_replaces_it() {
    let rig = Rig::start().await;
    std::fs::write(rig.settings_file(), "{ SECRET").unwrap();
    let message = error_of(rig.get("/api/settings").await, 500).await;
    assert!(message.contains("not valid"), "{message}");
    assert!(!message.contains("SECRET"), "{message}");
    let new = json!({"port": rig.proxy_port, "local": null});
    ok(rig.post("/api/settings", &new).await).await;
    ok(rig.get("/api/settings").await).await;
}

#[tokio::test]
async fn autostart_uses_the_register_function() {
    let rig = Rig::start().await;
    for on in [true, false] {
        let done = ok(rig.post("/api/autostart", &json!({"on": on})).await).await;
        assert!(done["message"].as_str().unwrap().contains("next login"));
        assert_eq!(ok(rig.get("/api/settings").await).await["autostart"], on);
    }
    assert_eq!(*rig.login.calls.lock().unwrap(), [true, false]);
    *rig.login.on.lock().unwrap() = None;
    let view = ok(rig.get("/api/settings").await).await;
    assert_eq!(view["autostart"], Value::Null);
    *rig.login.fails.lock().unwrap() = true;
    let response = rig.post("/api/autostart", &json!({"on": true})).await;
    let message = error_of(response, 500).await;
    assert!(!message.contains("INTERNAL-CAUSE"), "{message}");
}

#[tokio::test]
async fn the_proxy_of_this_process_needs_a_restart_after_a_port_change() {
    let own = free_port().await;
    let options = Options {
        own_port: Some(own),
        ..Options::default()
    };
    let rig = Rig::with(options).await;
    let view = ok(rig.get("/api/settings").await).await;
    assert_eq!(view["proxy"], proxy(own, "this_process", false));
    let new = json!({"port": free_port().await});
    let view = ok(rig.post("/api/settings", &new).await).await;
    assert_eq!(view["proxy"], proxy(own, "this_process", true));
}

#[tokio::test]
async fn a_different_process_can_run_the_proxy() {
    let other = proxy_server().await;
    let options = Options {
        proxy_port: Some(other),
        ..Options::default()
    };
    let rig = Rig::with(options).await;
    let view = ok(rig.get("/api/settings").await).await;
    assert_eq!(view["proxy"], proxy(other, "other_process", false));
    // The proxy of the start still runs on the old port.
    let new = json!({"port": free_port().await});
    let view = ok(rig.post("/api/settings", &new).await).await;
    assert_eq!(view["proxy"], proxy(other, "other_process", true));
}

#[tokio::test]
async fn an_override_shows_the_port_in_use_and_needs_no_restart() {
    let own = free_port().await;
    let flag = |port| {
        Some(Override {
            port,
            source: Source::Flag,
        })
    };
    let options = Options {
        own_port: Some(own),
        proxy_override: Some(Override {
            port: own,
            source: Source::Environment,
        }),
        // The harness listens on a different port. The view reports the port in use.
        ui_override: flag(5998),
        ..Options::default()
    };
    let rig = Rig::with(options).await;
    let new = json!({"port": 5000, "ui_port": 5001});
    let view = ok(rig.post("/api/settings", &new).await).await;
    assert_eq!(view["settings"]["port"], 5000);
    assert_eq!(
        view["proxy"],
        json!({"url": url(own), "state": "this_process", "restart_needed": false,
            "override": "environment"})
    );
    assert_eq!(view["ui"]["port"], rig.port);
    assert_eq!(view["ui"]["override"], "flag");
    // The agents use the port of the override.
    let list = ok(rig.get("/api/agents").await).await;
    assert_eq!(list["url"], url(own));
    let body = json!({"agent": "codex", "remove": false});
    let plan = ok(rig.post("/api/agents/preview", &body).await).await;
    assert_eq!(plan["after"], format!("{}/v1", url(own)));
}

#[tokio::test]
async fn a_saved_port_must_not_meet_an_override_port() {
    let options = Options {
        ui_override: Some(Override {
            port: 5998,
            source: Source::Flag,
        }),
        ..Options::default()
    };
    let rig = Rig::with(options).await;
    let before = std::fs::read_to_string(rig.settings_file()).unwrap();
    let body = json!({"port": 5998, "ui_port": 5001});
    let message = error_of(rig.post("/api/settings", &body).await, 400).await;
    assert!(message.contains("same port"), "{message}");
    assert_eq!(
        std::fs::read_to_string(rig.settings_file()).unwrap(),
        before
    );
    // The saved page port has no effect with the override, so this is permitted.
    ok(rig
        .post("/api/settings", &json!({"port": 5001, "ui_port": 5998}))
        .await)
    .await;
}

#[tokio::test]
async fn a_container_has_no_autostart() {
    let options = Options {
        container: Some(Vec::new()),
        ..Options::default()
    };
    let rig = Rig::with(options).await;
    let view = ok(rig.get("/api/settings").await).await;
    assert_eq!(view["container"], true);
    assert_eq!(view["autostart"], Value::Null);
    for on in [true, false] {
        let response = rig.post("/api/autostart", &json!({"on": on})).await;
        let message = error_of(response, 403).await;
        assert!(message.contains("restart policy"), "{message}");
    }
    assert!(rig.login.calls.lock().unwrap().is_empty());
}
