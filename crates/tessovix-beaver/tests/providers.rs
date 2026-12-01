//! The Beaver key and the saved providers: what leaves the proxy, and where it goes. Each server
//! is a fake on this machine. Each key is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

mod common;

use common::{CLIENT_KEY, PROVIDER_KEY, Rig, Server};
use reqwest::Method;
use serde_json::json;

const VERSION: (&str, &str) = ("anthropic-version", "2023-06-01");

#[tokio::test]
async fn the_beaver_key_selects_the_saved_provider_in_both_headers() {
    let rig = Rig::start().await;
    let bearer = format!("Bearer {}", rig.beaver);
    let saved_bearer = format!("Bearer {PROVIDER_KEY}");
    for (path, credential) in [
        ("/v1/chat/completions", ("authorization", bearer.as_str())),
        ("/v1/chat/completions", ("x-api-key", rig.beaver.as_str())),
        ("/v1/responses", ("authorization", bearer.as_str())),
        ("/v1/messages", ("x-api-key", rig.beaver.as_str())),
        (
            "/v1/messages/count_tokens",
            ("authorization", bearer.as_str()),
        ),
    ] {
        let headers = [
            credential,
            ("api-key", "client-secret"),
            ("cookie", "session=client-secret"),
        ];
        assert_eq!(rig.post(path, &headers).await.0, 200, "{path}");
        let seen = rig.provider.last();
        assert_eq!(seen.path, format!("/base{path}?x=1"));
        let messages = path.starts_with("/v1/messages");
        let (name, value, other) = if messages {
            ("x-api-key", PROVIDER_KEY, "authorization")
        } else {
            ("authorization", saved_bearer.as_str(), "x-api-key")
        };
        assert_eq!(seen.all(name), [value], "{path}");
        for absent in [other, "api-key", "cookie"] {
            assert!(seen.all(absent).is_empty(), "{path} {absent}");
        }
        // The Beaver key and the secrets of the client stay in Beaver.
        let text = format!("{:?}{}", seen.headers, seen.path);
        assert!(!text.contains(&rig.beaver[7..]) && !text.contains("client-secret"));
    }
    assert_eq!(rig.default.count(), 0);
    let profile = rig.profile_text(3).await;
    assert!(!profile.contains(PROVIDER_KEY) && !profile.contains(&rig.beaver[7..]));
}

#[tokio::test]
async fn bearer_messages_auth_sends_the_key_as_a_bearer() {
    let rig = Rig::start().await;
    rig.update_provider("bearer");
    rig.settle().await;
    let headers = [("x-api-key", rig.beaver.as_str()), VERSION];
    for path in ["/v1/messages", "/v1/models"] {
        let method = if path == "/v1/models" {
            Method::GET
        } else {
            Method::POST
        };
        assert_eq!(rig.send(method, path, &headers).await.0, 200);
        let seen = rig.provider.last();
        assert_eq!(
            seen.all("authorization"),
            [format!("Bearer {PROVIDER_KEY}")]
        );
        assert!(seen.all("x-api-key").is_empty());
    }
}

#[tokio::test]
async fn a_wrong_or_old_beaver_key_gets_401_and_nothing_goes_out() {
    let rig = Rig::start().await;
    let old = rig.beaver.clone();
    let new = rig.store().new_beaver_key().unwrap();
    rig.settle().await;
    let never = format!("beaver-{}", "0".repeat(64));
    for key in [old.as_str(), never.as_str(), "beaver-x"] {
        let bearer = format!("Bearer {key}");
        for header in [("authorization", bearer.as_str()), ("x-api-key", key)] {
            for path in ["/v1/chat/completions", "/v1/messages", "/v1/other"] {
                let (status, body) = rig.post(path, &[header, VERSION]).await;
                assert_eq!(status, 401, "{path}");
                assert_eq!(body["error"]["type"], "authentication_error");
                assert!(!body.to_string().contains(&key[7..]) || key == "beaver-x");
            }
        }
    }
    // Also a request for the local model goes nowhere.
    let (status, _) = rig.local_model(&[("x-api-key", old.as_str())]).await;
    assert_eq!(status, 401);
    assert_eq!(rig.total(), 0);
    let headers = [("x-api-key", new.as_str())];
    assert_eq!(rig.post("/v1/chat/completions", &headers).await.0, 200);
    assert_eq!(rig.total(), 1);
}

#[tokio::test]
async fn a_request_without_the_beaver_key_never_gets_the_saved_key() {
    let rig = Rig::start().await;
    let bearer = format!("Bearer {CLIENT_KEY}");
    let headers = [
        ("authorization", bearer.as_str()),
        ("x-forwarded-for", "127.0.0.1"),
        ("forwarded", "for=127.0.0.1;host=localhost"),
        ("x-forwarded-host", "localhost"),
    ];
    for path in ["/v1/chat/completions", "/v1/messages", "/v1/responses"] {
        assert_eq!(rig.post(path, &headers).await.0, 200);
        // As before: the key of the client goes to the default provider.
        let seen = rig.default.last();
        assert_eq!(seen.all("authorization"), [bearer.as_str()]);
        assert!(!format!("{:?}", seen.headers).contains(PROVIDER_KEY));
    }
    assert_eq!(rig.post("/v1/chat/completions", &[]).await.0, 200);
    assert!(rig.default.last().all("authorization").is_empty());
    assert_eq!(rig.provider.count(), 0);
}

#[tokio::test]
async fn a_subscription_token_is_refused_also_with_the_beaver_key() {
    let rig = Rig::start().await;
    let headers = [
        ("x-api-key", rig.beaver.as_str()),
        ("authorization", "Bearer sk-ant-oat01-invented"),
        VERSION,
    ];
    for path in ["/v1/messages", "/v1/chat/completions"] {
        let (status, body) = rig.post(path, &headers).await;
        assert_eq!(status, 403);
        assert_eq!(body["error"]["type"], "permission_error");
    }
    assert_eq!(rig.total(), 0);
}

#[tokio::test]
async fn the_real_anthropic_base_does_not_refuse_the_beaver_key() {
    let rig = Rig::with_anthropic_base("https://api.anthropic.com").await;
    let bearer = format!("Bearer {}", rig.beaver);
    let headers = [("authorization", bearer.as_str()), VERSION];
    assert_eq!(rig.post("/v1/messages", &headers).await.0, 200);
    assert_eq!(rig.provider.count(), 1);
}

#[tokio::test]
async fn the_local_model_goes_to_the_engine_without_any_key() {
    let rig = Rig::start().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    assert_eq!(rig.local_model(&headers).await.0, 200);
    let seen = rig.engine.last();
    assert!(seen.all("x-api-key").is_empty() && seen.all("authorization").is_empty());
    assert_eq!((rig.provider.count(), rig.default.count()), (0, 0));
}

#[tokio::test]
async fn no_selected_provider_or_no_enabled_key_sends_nothing() {
    let rig = Rig::start().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    rig.change(json!({"action": "select", "api": "chat", "provider": null}));
    let id = rig.provider_id();
    let file = rig.store().read().unwrap().unwrap();
    let key_id = &file.providers[0].keys[0].id;
    rig.change(
        json!({"action": "update_key", "provider": id, "key_id": key_id,
        "name": "main", "enabled": false}),
    );
    rig.settle().await;
    for (path, word) in [
        ("/v1/chat/completions", "No provider is selected"),
        ("/v1/messages", "no enabled key"),
    ] {
        let (status, body) = rig.post(path, &headers).await;
        assert_eq!(status, 400);
        assert_eq!(body["error"]["type"], "invalid_request_error");
        let message = body["error"]["message"].as_str().unwrap();
        assert!(message.contains(word), "{message}");
    }
    assert_eq!(rig.post("/other", &headers).await.0, 404);
    assert_eq!(rig.total(), 0);
}

#[tokio::test]
async fn a_redirect_of_a_provider_is_not_followed() {
    let rig = Rig::start().await;
    let other = Server::start().await;
    rig.provider.redirect_to(format!("{}/steal", other.url));
    let beaver = [("x-api-key", rig.beaver.as_str())];
    let (status, body) = rig.post("/v1/messages", &beaver).await;
    assert_eq!(status, 502);
    assert_eq!(body["error"]["type"], "bad_gateway");
    assert!(!body.to_string().contains("steal"));
    // A request with the key of the client gets the redirect, and Beaver does not follow it.
    rig.default.redirect_to(format!("{}/steal", other.url));
    let client = [("x-api-key", CLIENT_KEY)];
    assert_eq!(rig.post("/v1/chat/completions", &client).await.0, 307);
    assert_eq!(other.count(), 0);
}

#[tokio::test]
async fn an_invalid_or_removed_file_fails_closed() {
    for bad in [Some("{"), None] {
        let rig = Rig::start().await;
        let headers = [("x-api-key", rig.beaver.as_str())];
        assert_eq!(rig.post("/v1/messages", &headers).await.0, 200);
        let path = rig.store().path().to_owned();
        match bad {
            Some(text) => std::fs::write(&path, text).unwrap(),
            None => std::fs::remove_file(&path).unwrap(),
        }
        rig.settle().await;
        assert_eq!(rig.post("/v1/messages", &headers).await.0, 401);
        assert_eq!(rig.total(), 1);
    }
}

#[tokio::test]
async fn a_missing_master_key_sends_nothing() {
    let rig = Rig::start().await;
    std::fs::remove_file(rig.home.join("data/master.key")).unwrap();
    rig.settle().await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    let (status, body) = rig.post("/v1/messages", &headers).await;
    assert_eq!(status, 400);
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("cannot read the saved key"), "{message}");
    assert_eq!(rig.total(), 0);
}

#[tokio::test]
async fn the_price_belongs_to_the_seller_that_got_the_request() {
    // The default address has the DeepSeek prices. The saved provider is a different seller.
    let rig = Rig::with_openai_base("https://api.deepseek.com").await;
    let headers = [("x-api-key", rig.beaver.as_str())];
    let path = "/v1/chat/completions";
    assert_eq!(rig.model(path, "deepseek-v4-pro", &headers).await.0, 200);
    let profile = rig.profile_text(1).await;
    assert!(profile.contains(r#""input_tokens":1000"#), "{profile}");
    assert!(profile.contains(r#""cost_usd":null"#), "{profile}");
}

#[tokio::test]
async fn a_saved_provider_at_the_address_of_this_proxy_gets_nothing() {
    for host in ["127.0.0.1", "localhost"] {
        let rig = Rig::start().await;
        rig.point_at(&format!("http://{host}:{}", rig.port()));
        rig.settle().await;
        let headers = [("x-api-key", rig.beaver.as_str()), VERSION];
        for path in ["/v1/chat/completions", "/v1/messages", "/v1/models"] {
            let (status, body) = rig.post(path, &headers).await;
            assert_eq!(status, 400, "{host} {path}");
            assert_eq!(body["error"]["type"], "invalid_request_error");
            let message = body["error"]["message"].as_str().unwrap();
            assert!(message.contains("address of this proxy"), "{message}");
        }
        // A second hop would send the saved key to the default provider.
        assert_eq!(rig.total(), 0, "{host}");
        assert!(rig.profile_text(0).await.is_empty());
    }
}

#[tokio::test]
async fn no_credential_header_of_the_client_reaches_a_saved_provider() {
    let rig = Rig::start().await;
    let removed = [
        "proxy-auth",
        "x-auth-key",
        "api-key",
        "x-goog-api-key",
        "x-apikey",
        "x-amz-security-token",
        "x-client-secret",
        "cookie",
        "chatgpt-account-id",
        "openai-organization",
        "openai-project",
    ];
    let kept = [
        "anthropic-version",
        "anthropic-beta",
        "openai-beta",
        "accept",
        "user-agent",
        "session_id",
        "x-session-id",
    ];
    let mut headers = vec![("authorization", format!("Bearer {}", rig.beaver))];
    headers.extend(removed.map(|name| (name, "client-secret".to_owned())));
    headers.extend(kept.map(|name| (name, "client-value".to_owned())));
    let headers: Vec<_> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
    assert_eq!(rig.post("/v1/chat/completions", &headers).await.0, 200);
    let seen = rig.provider.last();
    for name in removed {
        assert!(seen.all(name).is_empty(), "{name}");
    }
    for name in kept {
        assert_eq!(seen.all(name), ["client-value"], "{name}");
    }
    assert_eq!(seen.all("content-type"), ["application/json"]);
    let saved = format!("Bearer {PROVIDER_KEY}");
    assert_eq!(seen.all("authorization"), [saved]);
}
