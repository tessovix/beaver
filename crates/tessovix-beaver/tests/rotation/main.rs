//! Rotation of the keys of one provider: which key each try gets, and what the client gets.
//! Each server is a fake on this machine. Each key is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

#[allow(dead_code, reason = "each test file uses a part of the rig")]
#[path = "../common/mod.rs"]
mod common;
mod mock;
mod refused;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{CLIENT_KEY, PROVIDER_KEY as ONE, Rig};
use mock::{Mock, OK, Reply, status};
use serde_json::{Value, json};
use tessovix_beaver::models::update_due;
use tessovix_beaver::providers::SavedKey;

const TWO: &str = "sk-second-invented-0123456789";
const THREE: &str = "sk-third-invented-0123456789";
const CHAT: &str = "/v1/chat/completions";
const BODY: &str = r#"{"model":"some-model","messages":[{"role":"user","content":"hi"}]}"#;

/// A proxy whose provider is a mock with the keys `ONE`, `TWO`, and `THREE`.
async fn start(rotate: bool) -> (Rig, Mock) {
    let rig = Rig::start().await;
    let mock = Mock::default();
    rig.point_at(&mock.start().await);
    let id = rig.provider_id();
    for key in [TWO, THREE] {
        rig.change(json!({"action": "add_key", "provider": id, "name": "more", "key": key}));
    }
    rig.change(json!({"action": "set_rotate", "id": id, "rotate": rotate}));
    (rig, mock)
}

async fn ready(rotate: bool) -> (Rig, Mock) {
    let (rig, mock) = start(rotate).await;
    rig.settle().await;
    (rig, mock)
}

/// The status, the headers, and the body that the client gets.
async fn send(rig: &Rig, path: &str, key: &str) -> (u16, reqwest::header::HeaderMap, String) {
    let url = format!("http://127.0.0.1:{}{path}", rig.port());
    let client = reqwest::Client::new();
    let request = client.post(url).header("x-api-key", key);
    let request = request.header("content-type", "application/json");
    let response = request.body(BODY).send().await.unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    (status, headers, response.text().await.unwrap())
}

async fn chat(rig: &Rig) -> u16 {
    send(rig, CHAT, &rig.beaver).await.0
}

fn saved_keys(rig: &Rig) -> Vec<SavedKey> {
    rig.store().read().unwrap().unwrap().providers[0]
        .keys
        .clone()
}

/// Waits for a write of the proxy.
async fn wait_for<T>(mut read: impl FnMut() -> Option<T>) -> T {
    for _ in 0..500 {
        if let Some(value) = read() {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no write");
}

async fn state_file(rig: &Rig, entries: usize) -> (String, Value) {
    let path = rig.home.join("data/key-state.json");
    wait_for(|| {
        let text = std::fs::read_to_string(&path).ok()?;
        let value: Value = serde_json::from_str(&text).unwrap();
        (value.as_object()?.len() == entries).then_some((text, value))
    })
    .await
}

fn limit(seconds: u32) -> Reply {
    Reply {
        header: Some(("retry-after", seconds.to_string())),
        ..status(429)
    }
}

#[tokio::test]
async fn with_the_switch_off_there_is_one_try_with_the_first_key() {
    let (rig, mock) = ready(false).await;
    for reply in [limit(60), status(401), status(402)] {
        let code = reply.status;
        mock.script(ONE, [reply]);
        for _ in 0..2 {
            let (got, headers, body) = send(&rig, CHAT, &rig.beaver).await;
            assert_eq!((got, body), (code, format!("reply {code}")));
            assert_eq!(headers["x-mock"], "yes");
            assert_eq!(mock.keys(), [ONE]);
        }
    }
    assert!(saved_keys(&rig).iter().all(|key| key.enabled));
    assert!(!rig.home.join("data/key-state.json").exists());
}

#[tokio::test]
async fn a_429_moves_to_the_next_key_and_the_pause_holds() {
    let (rig, mock) = ready(true).await;
    mock.script(ONE, [limit(3600)]);
    for (path, header) in [(CHAT, "authorization"), ("/v1/messages", "x-api-key")] {
        let (code, _, body) = send(&rig, path, &rig.beaver).await;
        assert_eq!((code, body.as_str()), (200, OK), "{path}");
        let got = mock.take();
        // The second path comes after the pause started, so it uses only the second key.
        let want: &[&str] = if path == CHAT { &[ONE, TWO] } else { &[TWO] };
        let keys: Vec<_> = got.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, want);
        for (try_, key) in got.iter().zip(want) {
            let value = if header == "x-api-key" {
                (*key).to_owned()
            } else {
                format!("Bearer {key}")
            };
            assert_eq!(try_.headers[header], value.as_str());
            assert_eq!(try_.headers.get_all(header).iter().count(), 1);
            assert_eq!(try_.body, BODY.as_bytes());
            assert!(!format!("{:?}", try_.headers).contains(&rig.beaver[7..]));
        }
    }
    let (text, state) = state_file(&rig, 1).await;
    let entry = &state[&saved_keys(&rig)[0].id];
    assert_eq!(entry["status"], 429);
    assert!(entry["until_ms"].as_u64().is_some());
    for secret in [ONE, TWO, THREE, "ciphertext", &rig.beaver[7..]] {
        assert!(!text.contains(secret), "{text}");
    }
    // One row for each client request, with the status that the client got.
    let profile = rig.profile_text(2).await;
    assert_eq!(profile.lines().count(), 2, "{profile}");
    assert_eq!(profile.matches(r#""status":200"#).count(), 2);
}

#[tokio::test]
async fn the_last_reply_comes_back_then_all_paused_sends_nothing() {
    let (rig, mock) = ready(true).await;
    mock.script(ONE, [limit(200)]);
    mock.script(TWO, [status(402)]);
    mock.script(THREE, [limit(100)]);
    let (code, headers, body) = send(&rig, CHAT, &rig.beaver).await;
    assert_eq!((code, body.as_str()), (429, "reply 429"));
    assert_eq!(
        (&headers["x-mock"], &headers["retry-after"]),
        (&"yes".parse().unwrap(), &"100".parse().unwrap())
    );
    assert_eq!(mock.keys(), [ONE, TWO, THREE]);
    let (code, headers, body) = send(&rig, CHAT, &rig.beaver).await;
    assert_eq!(code, 429);
    let seconds: u64 = headers["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((90..=100).contains(&seconds), "{seconds}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["error"]["type"], "rate_limit_error");
    assert!(mock.take().is_empty());
}

#[tokio::test]
async fn each_other_status_gets_one_try() {
    let (rig, mock) = ready(true).await;
    for code in [400, 404, 408, 500, 503, 529, 307] {
        mock.script(ONE, [status(code)]);
        // Beaver refuses a redirect of a saved provider.
        let want = if code == 307 { 502 } else { code };
        assert_eq!(chat(&rig).await, want);
        assert_eq!(mock.keys(), [ONE], "{code}");
    }
}

#[tokio::test]
async fn a_redirect_of_a_later_try_is_refused_and_turns_no_key_off() {
    let (rig, mock) = ready(true).await;
    mock.script(ONE, [status(401)]);
    mock.script(TWO, [status(307)]);
    assert_eq!(chat(&rig).await, 502);
    assert_eq!(mock.keys(), [ONE, TWO]);
    state_file(&rig, 1).await;
    assert!(saved_keys(&rig)[0].enabled);
}

#[tokio::test]
async fn a_success_ends_the_pause_in_the_file() {
    let (rig, mock) = ready(true).await;
    // A wait of one second ends soon. Then the first key is first again.
    mock.script(ONE, [limit(1), status(200)]);
    assert_eq!(chat(&rig).await, 200);
    state_file(&rig, 1).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    mock.take();
    assert_eq!(chat(&rig).await, 200);
    assert_eq!(mock.keys(), [ONE]);
    state_file(&rig, 0).await;
}

#[tokio::test]
async fn free_only_never_moves_between_a_free_key_and_a_paid_key() {
    for free_first in [true, false] {
        let (rig, mock) = start(true).await;
        let keys = saved_keys(&rig);
        // The first and the third key have one value, the second key has the other.
        for (key, free_only) in keys.iter().zip([free_first, !free_first, free_first]) {
            rig.change(
                json!({"action": "update_key", "provider": rig.provider_id(),
                "key_id": key.id, "name": "k", "enabled": true, "free_only": free_only}),
            );
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let now = u64::try_from(now.as_millis()).unwrap();
        update_due(&Arc::new(rig.store()), rig.port(), now, true).await;
        rig.settle().await;
        mock.script(ONE, [limit(100)]);
        mock.script(THREE, [limit(100)]);
        assert_eq!(chat(&rig).await, 429);
        assert_eq!(mock.keys(), [ONE, THREE], "{free_first}");
        assert_eq!(chat(&rig).await, 429);
        assert!(mock.take().is_empty());
    }
}

#[tokio::test]
async fn a_request_without_the_beaver_key_never_rotates() {
    let mock = Mock::default();
    let base = mock.start().await;
    let rig = Rig::with_openai_base(&base).await;
    rig.point_at(&base);
    let id = rig.provider_id();
    rig.change(json!({"action": "add_key", "provider": id, "name": "more", "key": TWO}));
    rig.change(json!({"action": "set_rotate", "id": id, "rotate": true}));
    rig.settle().await;
    mock.script(CLIENT_KEY, [limit(100)]);
    for _ in 0..2 {
        assert_eq!(send(&rig, CHAT, CLIENT_KEY).await.0, 429);
        assert_eq!(mock.keys(), [CLIENT_KEY]);
    }
    // The local model does not rotate and needs no saved key.
    mock.script(ONE, [limit(100)]);
    mock.script(TWO, [limit(100)]);
    assert_eq!(chat(&rig).await, 429);
    assert_eq!(rig.local_model(&[("x-api-key", &rig.beaver)]).await.0, 200);
    assert_eq!(rig.engine.count(), 1);
}
