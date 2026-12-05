#![allow(clippy::unwrap_used, reason = "test code")]

use reqwest::{Method, RequestBuilder, header};
use serde_json::{Value, json};

use crate::ui::harness::{Rig, error_of};

const KEY: &str = "sk-test-0123456789abcdef";

async fn ok(response: reqwest::Response) -> Value {
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, 200, "{body}");
    body
}

async fn change(rig: &Rig, body: Value) -> Value {
    ok(rig.post("/api/providers", &body).await).await
}

/// A provider with one key. Returns the view.
async fn saved(rig: &Rig) -> Value {
    let add = json!({"action": "add_provider", "name": "Example",
        "base_url": "https://api.example.com/", "messages_auth": "bearer"});
    let view = change(rig, add).await;
    let id = &view["providers"][0]["id"];
    let add = json!({"action": "add_key", "provider": id, "name": "main", "key": KEY});
    change(rig, add).await
}

fn providers_file(rig: &Rig) -> std::path::PathBuf {
    rig.home.0.join("config/beaver/providers.json")
}

/// True if `text` holds a saved key, its ciphertext, or the master key variable.
fn assert_no_secret(rig: &Rig, text: &str) {
    assert!(!text.contains(KEY) && !text.contains(&KEY[..20]), "{text}");
    for word in ["ciphertext", "nonce", "sha256"] {
        assert!(!text.contains(word), "{text}");
    }
    let file = std::fs::read_to_string(providers_file(rig)).unwrap();
    let file: Value = serde_json::from_str(&file).unwrap();
    for pointer in ["/providers/0/keys/0/ciphertext", "/beaver_key_sha256"] {
        if let Some(secret) = file.pointer(pointer).and_then(Value::as_str) {
            assert!(!text.contains(secret), "{text}");
        }
    }
}

#[tokio::test]
async fn the_page_adds_a_provider_and_never_gets_a_key_back() {
    let rig = Rig::start().await;
    let empty = ok(rig.get("/api/providers").await).await;
    assert_eq!(empty["providers"], json!([]));
    assert_eq!(empty["beaver_key"], false);
    assert_eq!(empty["error"], Value::Null);
    assert_eq!(
        empty["proxy_url"],
        format!("http://127.0.0.1:{}", rig.proxy_port)
    );
    assert_eq!(empty["presets"][0]["base_url"], "https://api.xkiro.com");
    assert_eq!(empty["presets"][1]["messages_auth"], "bearer");

    let view = saved(&rig).await;
    let provider = &view["providers"][0];
    assert_eq!(provider["base_url"], "https://api.example.com");
    let key = &provider["keys"][0];
    assert_eq!(key["last4"], "cdef");
    assert_eq!(key["readable"], true);
    assert_eq!(key["enabled"], true);
    let select = json!({"action": "select", "api": "messages", "provider": provider["id"]});
    let view = change(&rig, select).await;
    assert_eq!(view["selected"]["messages"], provider["id"]);
    assert_no_secret(&rig, &view.to_string());

    let made = ok(rig.post("/api/providers/beaver-key", &json!({})).await).await;
    let beaver = made["key"].as_str().unwrap();
    assert!(beaver.starts_with("beaver-") && beaver.len() == 71);
    // The new key shows one time only.
    let text = rig.get("/api/providers").await.text().await.unwrap();
    assert!(!text.contains(&beaver[7..]));
    assert_no_secret(&rig, &text);
    let view: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(view["beaver_key"], true);
}

#[tokio::test]
async fn a_refused_change_gives_no_input_back() {
    let rig = Rig::start().await;
    let view = saved(&rig).await;
    let id = view["providers"][0]["id"].clone();
    let before = std::fs::read_to_string(providers_file(&rig)).unwrap();
    let key = |key: &str| json!({"action": "add_key", "provider": id, "name": "n", "key": key});
    for (body, status) in [
        (key("sk-ant-oat01-SECRET"), 400),
        (key("beaver-SECRET"), 400),
        (key("SECRET SECRET"), 400),
        (
            json!({"action": "add_provider", "name": "n", "base_url": "http://SECRET.example"}),
            400,
        ),
        (json!({"action": "remove_provider", "id": "SECRET"}), 404),
        (json!({"action": "reveal", "key": "SECRET"}), 422),
        (
            json!({"action": "add_key", "provider": id, "key": "SECRET"}),
            422,
        ),
    ] {
        let response = rig.post("/api/providers", &body).await;
        let message = error_of(response, status).await;
        assert!(!message.contains("SECRET"), "{message}");
    }
    assert_eq!(
        std::fs::read_to_string(providers_file(&rig)).unwrap(),
        before
    );
}

#[tokio::test]
async fn a_master_key_problem_shows_and_stops_each_write() {
    let rig = Rig::start().await;
    let view = saved(&rig).await;
    let id = view["providers"][0]["id"].clone();
    let before = std::fs::read_to_string(providers_file(&rig)).unwrap();
    std::fs::remove_file(rig.home.0.join("data/beaver/master.key")).unwrap();
    let view = ok(rig.get("/api/providers").await).await;
    assert!(
        view["error"]
            .as_str()
            .unwrap()
            .contains("master key is missing")
    );
    assert_eq!(view["providers"][0]["keys"][0]["readable"], false);
    let add = json!({"action": "add_key", "provider": id, "name": "n", "key": KEY});
    error_of(rig.post("/api/providers", &add).await, 409).await;
    let response = rig.post("/api/providers/beaver-key", &json!({})).await;
    error_of(response, 409).await;
    assert_eq!(
        std::fs::read_to_string(providers_file(&rig)).unwrap(),
        before
    );
    assert!(!rig.home.0.join("data/beaver/master.key").exists());
}

#[tokio::test]
async fn an_invalid_file_shows_and_stays() {
    let rig = Rig::start().await;
    std::fs::write(providers_file(&rig), "{\"SECRET\": 1}").unwrap();
    let view = ok(rig.get("/api/providers").await).await;
    let error = view["error"].as_str().unwrap();
    assert!(
        error.contains("not valid") && !error.contains("SECRET"),
        "{error}"
    );
    let add = json!({"action": "add_provider", "name": "n", "base_url": "https://a.example"});
    error_of(rig.post("/api/providers", &add).await, 409).await;
    let text = std::fs::read_to_string(providers_file(&rig)).unwrap();
    assert_eq!(text, "{\"SECRET\": 1}");
}

/// Each route of the providers with a body that changes the file.
fn routes(rig: &Rig) -> [RequestBuilder; 4] {
    let add = json!({"action": "add_provider", "name": "n", "base_url": "https://a.example"});
    [
        rig.bare(Method::GET, "/api/providers"),
        rig.bare(Method::POST, "/api/providers").json(&add),
        rig.bare(Method::POST, "/api/providers/beaver-key")
            .json(&json!({})),
        rig.bare(Method::POST, "/api/providers/models")
            .json(&json!({"provider": "p"})),
    ]
}

#[tokio::test]
async fn each_route_refuses_a_missing_or_wrong_token_also_with_spoofed_headers() {
    let rig = Rig::start().await;
    let wrong = "0".repeat(64);
    let spoofed = [
        ("x-forwarded-for", "127.0.0.1"),
        ("forwarded", "for=127.0.0.1;host=localhost"),
        ("x-real-ip", "127.0.0.1"),
        ("x-forwarded-host", "localhost"),
        ("authorization", "Bearer beaver-0"),
    ];
    for token in [None, Some(wrong.as_str()), Some("")] {
        for mut request in routes(&rig) {
            request = request.header(header::ORIGIN, rig.origin());
            for (name, value) in spoofed {
                request = request.header(name, value);
            }
            if let Some(token) = token {
                request = request.header("x-beaver-token", token);
            }
            error_of(request.send().await.unwrap(), 401).await;
        }
    }
    assert!(!providers_file(&rig).exists());
}

#[tokio::test]
async fn each_route_refuses_a_foreign_host_and_each_write_a_foreign_origin() {
    let rig = Rig::start().await;
    let host = format!("evil.example:{}", rig.port);
    for request in routes(&rig) {
        let request = request
            .header("x-beaver-token", &rig.token)
            .header(header::HOST, &host)
            .header(header::ORIGIN, format!("http://{host}"))
            .header("x-forwarded-host", format!("127.0.0.1:{}", rig.port));
        let message = error_of(request.send().await.unwrap(), 403).await;
        assert!(message.contains("Host"), "{message}");
    }
    for request in routes(&rig).into_iter().skip(1) {
        let request = request
            .header("x-beaver-token", &rig.token)
            .header(header::ORIGIN, "http://evil.example");
        let message = error_of(request.send().await.unwrap(), 403).await;
        assert!(message.contains("Origin"), "{message}");
    }
    assert!(!providers_file(&rig).exists());
}

#[tokio::test]
async fn no_route_gives_a_key_or_an_export() {
    let rig = Rig::start().await;
    saved(&rig).await;
    for path in [
        "/api/providers/export",
        "/api/providers/keys",
        "/api/providers/reveal",
        "/providers.json",
    ] {
        error_of(rig.get(path).await, 404).await;
    }
    error_of(rig.get("/api/providers/beaver-key").await, 405).await;
}

#[tokio::test]
async fn the_page_shows_the_limit_of_the_token_and_the_terms() {
    let rig = Rig::start().await;
    let response = rig.bare(Method::GET, "/").send().await.unwrap();
    let page = response.text().await.unwrap();
    assert!(page.contains("Another user of this machine can see the page token."));
    assert!(page.contains("https://beaver.tessovix.com/terms/"));
}

#[tokio::test]
async fn the_delegation_switch_needs_the_token_and_the_origin() {
    let rig = Rig::start().await;
    let view = saved(&rig).await;
    let provider = &view["providers"][0];
    assert_eq!(provider["delegate"], false);
    let on = json!({"action": "set_delegate", "id": provider["id"], "delegate": true});
    let post = || rig.bare(Method::POST, "/api/providers").json(&on);
    let no_origin = post().header("x-beaver-token", &rig.token);
    assert_eq!(no_origin.send().await.unwrap().status(), 403);
    let no_token = post().header(header::ORIGIN, rig.origin());
    assert_eq!(no_token.send().await.unwrap().status(), 401);
    let view = ok(rig.get("/api/providers").await).await;
    assert_eq!(view["providers"][0]["delegate"], false);
    let view = change(&rig, on).await;
    assert_eq!(view["providers"][0]["delegate"], true);
}

#[tokio::test]
async fn the_page_shows_rotation_a_pause_and_a_key_that_beaver_turned_off() {
    let rig = Rig::start().await;
    let view = saved(&rig).await;
    let id = view["providers"][0]["id"].clone();
    assert_eq!(view["providers"][0]["rotate"], false);
    let set = json!({"action": "set_rotate", "id": id, "rotate": true});
    let view = change(&rig, set).await;
    let provider = &view["providers"][0];
    assert_eq!(provider["rotate"], true);
    let key = &provider["keys"][0];
    assert_eq!(
        (&key["paused"], &key["off_reason"]),
        (&Value::Null, &Value::Null)
    );

    let state = rig.home.0.join("data/beaver/key-state.json");
    let key_id = key["id"].as_str().unwrap();
    let paused = |view: Value| view["providers"][0]["keys"][0]["paused"].clone();
    for (until_ms, shown) in [(4_000_000_000_000u64, true), (1, false)] {
        let pause = json!({"until_ms": until_ms, "status": 429});
        std::fs::write(&state, json!({ key_id: pause.clone() }).to_string()).unwrap();
        let got = paused(ok(rig.get("/api/providers").await).await);
        assert_eq!(got, if shown { pause } else { Value::Null });
    }
    std::fs::write(&state, "{").unwrap();
    assert_eq!(
        paused(ok(rig.get("/api/providers").await).await),
        Value::Null
    );

    let reason = json!({"cause": "blocked", "at_ms": 5});
    let text = std::fs::read_to_string(providers_file(&rig)).unwrap();
    let mut file: Value = serde_json::from_str(&text).unwrap();
    file["providers"][0]["keys"][0]["off_reason"] = reason.clone();
    std::fs::write(providers_file(&rig), file.to_string()).unwrap();
    let view = ok(rig.get("/api/providers").await).await;
    assert_eq!(view["providers"][0]["keys"][0]["off_reason"], reason);
}

#[test]
fn a_pause_that_ended_does_not_show_at_the_time_of_the_read() {
    use super::provider_view;
    use crate::models::Cache;
    use crate::providers::{MessagesAuth, Provider, SavedKey};
    use crate::serve::Pause;
    use std::collections::BTreeMap;

    let key = SavedKey {
        id: "k1".to_owned(),
        name: "main".to_owned(),
        last4: String::new(),
        nonce: String::new(),
        ciphertext: String::new(),
        enabled: true,
        free_only: false,
        off_reason: None,
    };
    let provider = Provider {
        id: "p1".to_owned(),
        name: "Fake".to_owned(),
        base_url: "https://api.example.com".to_owned(),
        messages_auth: MessagesAuth::default(),
        delegate: false,
        rotate: true,
        keys: vec![key],
    };
    let pauses = BTreeMap::from([(
        "k1".to_owned(),
        Pause {
            until_ms: 1_000,
            status: 429,
        },
    )]);
    let shown = |now_ms| {
        let view = provider_view(&provider, None, &Cache::default(), &pauses, now_ms);
        view.keys[0].paused.is_some()
    };
    assert!(shown(999));
    assert!(!shown(1_000));
    assert!(!shown(5_000));
}

#[tokio::test]
async fn the_view_tells_if_the_plugin_is_on_and_shows_no_value() {
    let rig = Rig::start().await;
    let off = ok(rig.get("/api/providers").await).await;
    assert_eq!(off["plugin_enabled"], false);
    let file = rig.home.0.join(".claude/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        r#"{"enabledPlugins":{"beaver@tessovix":true},"secret":"TOPSECRET"}"#,
    )
    .unwrap();
    let text = rig.get("/api/providers").await.text().await.unwrap();
    assert!(!text.contains("TOPSECRET"));
    let on: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(on["plugin_enabled"], true);
    std::fs::write(&file, "{bad json TOPSECRET").unwrap();
    let text = rig.get("/api/providers").await.text().await.unwrap();
    assert!(!text.contains("TOPSECRET"));
    assert!(text.contains(r#""plugin_enabled":false"#));
}
