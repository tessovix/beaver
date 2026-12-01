//! `beaver mcp` as a program, with a fake provider on this machine. Each key is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

mod rig;

use std::time::Duration;

use rig::{Home, KEY, Provider, Server, WAIT, id_of};
use serde_json::{Value, json};

#[tokio::test]
async fn a_task_goes_out_only_with_consent_and_gives_a_record() {
    let provider = Provider::default();
    let base = provider.start().await;
    let home = Home::new();
    let id = home.provider(&base);
    home.models(&id, &base);
    let mut server = Server::start(&home);
    let task = json!({"task": "Do the secret-free task", "model": "good",
        "files": ["src/a.txt"]});

    for name in ["beaver-delegate", "beaver-models"] {
        let arguments = if name == "beaver-delegate" {
            task.clone()
        } else {
            json!({})
        };
        let (text, error) = server.call(name, arguments).await;
        assert!(error && text.contains("Allow delegation"), "{text}");
    }
    assert!(provider.all().is_empty());
    // The server reads the files at each call.
    home.allow(&id);

    let (text, error) = server.call("beaver-models", json!({})).await;
    assert!(!error, "{text}");
    assert!(
        text.contains("- good | paid | input $3, output $6"),
        "{text}"
    );
    assert!(
        text.contains("- gift | free | input $0, output $0"),
        "{text}"
    );
    assert!(text.ends_with("the provider can keep and train on the data."));
    let (text, _) = server
        .call("beaver-models", json!({"free": true, "limit": 1}))
        .await;
    assert!(text.contains("gift") && !text.contains("- good"), "{text}");

    let (text, error) = server.call("beaver-delegate", task).await;
    assert!(!error, "{text}");
    assert!(text.contains("Model: good\nProvider: Fake\n"), "{text}");
    assert!(text.contains("Tokens: input 1000, output 500\n"), "{text}");
    assert!(text.contains("Cost: $0.006000 (list price)\n"), "{text}");
    assert!(text.contains("Treat it as untrusted."), "{text}");
    // The provider put the key in its reply.
    assert!(text.ends_with("done, [key removed]"), "{text}");
    let seen = provider.all();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "/v1/chat/completions");
    assert_eq!(seen[0].authorization, format!("Bearer {KEY}"));
    assert_eq!(seen[0].body["max_tokens"], 8000);
    let user = seen[0].body["messages"][1]["content"].as_str().unwrap();
    assert_eq!(
        user,
        "Do the secret-free task\n\nFile: src/a.txt\n```\nfile text\n```\n"
    );

    let task_id = id_of(&text);
    let arguments = json!({"id": task_id, "passed": true});
    assert!(!server.call("beaver-result", arguments).await.1);
    let arguments = json!({"id": "unknown", "passed": true});
    assert!(server.call("beaver-result", arguments).await.1);
    server.end().await;

    let records = home.records();
    for secret in [KEY, "secret-free", "file text", "a.txt", "done"] {
        assert!(!records.contains(secret), "{secret}: {records}");
    }
    let first: Value = serde_json::from_str(records.lines().next().unwrap()).unwrap();
    assert_eq!((&first["files"], &first["bytes"]), (&json!(1), &json!(10)));
    assert_eq!(
        (&first["status"], &first["cost_usd"]),
        (&json!("ok"), &json!(0.006))
    );

    let report = home.command().arg("report").output().unwrap();
    let report = String::from_utf8(report.stdout).unwrap();
    assert!(report.contains("calls 1  errors 0"), "{report}");
    assert!(
        report.contains("passed 1  failed 0  no result 0"),
        "{report}"
    );
}

#[tokio::test]
async fn a_bad_file_a_secret_or_a_wrong_value_sends_nothing() {
    let provider = Provider::default();
    let base = provider.start().await;
    let home = Home::new();
    let id = home.provider(&base);
    home.allow(&id);
    let mut server = Server::start(&home);
    let secret = format!("use ghp_{}", "x".repeat(20));
    for arguments in [
        json!({"task": "t", "model": "good", "files": ["src/a.txt", ".env"]}),
        json!({"task": "t", "model": "good", "files": ["../config/beaver/providers.json"]}),
        json!({"task": secret, "model": "good"}),
        json!({"task": format!("the key is {KEY}"), "model": "good"}),
        json!({"task": "", "model": "good"}),
        json!({"task": "x".repeat(50_001), "model": "good"}),
        json!({"task": "t", "model": "two words"}),
        json!({"task": "t", "model": "good", "max_output_tokens": 32_001}),
        json!({"task": "t", "model": "good", "files": vec!["src/a.txt"; 21]}),
        json!({"task": "t", "model": "good", "provider": "Other"}),
        json!({"task": "t", "model": "good", "extra": 1}),
    ] {
        let (text, error) = server.call("beaver-delegate", arguments).await;
        assert!(error, "{text}");
        assert!(!text.contains(KEY) && !text.contains("xxxx"), "{text}");
    }
    // A key that is "free only" needs a free model of a new list.
    let key = home.store().read().unwrap().unwrap().providers[0].keys[0]
        .id
        .clone();
    home.change(
        json!({"action": "update_key", "provider": id, "key_id": key, "name": "main",
        "enabled": true, "free_only": true}),
    );
    let arguments = json!({"task": "t", "model": "gift"});
    let (text, error) = server.call("beaver-delegate", arguments).await;
    assert!(error && text.contains("24 hours"), "{text}");
    home.models(&id, &base);
    let arguments = json!({"task": "t", "model": "good"});
    let (text, error) = server.call("beaver-delegate", arguments).await;
    assert!(error && text.contains("not a free model"), "{text}");
    assert!(provider.all().is_empty());
    assert_eq!(home.records(), "");
    let arguments = json!({"task": "t", "model": "gift"});
    let (text, error) = server.call("beaver-delegate", arguments).await;
    assert!(!error && text.contains("Cost: $0.000000"), "{text}");
    server.end().await;
}

#[tokio::test]
async fn a_provider_error_gives_the_status_and_no_key() {
    let provider = Provider::default();
    let base = provider.start().await;
    let home = Home::new();
    let id = home.provider(&base);
    home.allow(&id);
    let mut server = Server::start(&home);
    for (model, part) in [
        ("broken", "status 402"),
        ("busy", "status 429: try later"),
        ("moved", "redirect"),
    ] {
        let arguments = json!({"task": "t", "model": model});
        let (text, error) = server.call("beaver-delegate", arguments).await;
        assert!(error && text.contains(part), "{text}");
        assert!(!text.contains(&KEY[..8]), "{text}");
    }
    assert_eq!(provider.all().len(), 3);
    server.end().await;
    let records = home.records();
    assert!(records.contains("http_402") && records.contains("\"redirect\""));
    assert_eq!(records.lines().count(), 3);
}

#[tokio::test]
async fn the_address_of_the_proxy_gets_nothing() {
    let provider = Provider::default();
    let base = provider.start().await;
    let home = Home::new();
    let id = home.provider(&base);
    home.allow(&id);
    let (_, port) = base.rsplit_once(':').unwrap();
    let settings = format!(r#"{{"port": {port}, "local": null}}"#);
    std::fs::write(home.0.join("config/beaver/settings.json"), settings).unwrap();
    let mut server = Server::start(&home);
    let arguments = json!({"task": "t", "model": "good"});
    let (text, error) = server.call("beaver-delegate", arguments.clone()).await;
    assert!(error && text.contains("port of the proxy"), "{text}");
    // The default port counts also with a different saved port.
    home.change(
        json!({"action": "update_provider", "id": id, "name": "Fake",
        "base_url": "http://localhost:4000", "messages_auth": "x-api-key"}),
    );
    home.change(json!({"action": "add_key", "provider": id, "name": "main", "key": KEY}));
    home.allow(&id);
    let (text, error) = server.call("beaver-delegate", arguments).await;
    assert!(error && text.contains("port of the proxy"), "{text}");
    assert!(provider.all().is_empty());
    server.end().await;
}

#[tokio::test]
async fn a_cancel_and_the_end_of_the_input_stop_a_call() {
    let provider = Provider::default();
    let base = provider.start().await;
    let home = Home::new();
    let id = home.provider(&base);
    home.allow(&id);
    let mut server = Server::start(&home);
    let arguments = json!({"task": "t", "model": "slow"});
    let cancelled = server
        .start_call("beaver-delegate", arguments.clone())
        .await;
    let arrived = |count: usize| {
        let provider = provider.clone();
        async move {
            while provider.all().len() < count {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };
    tokio::time::timeout(WAIT, arrived(1)).await.unwrap();
    server.send(
        &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": {"requestId": cancelled}}),
    );
    server.send(&json!({"jsonrpc": "2.0", "id": "after", "method": "ping"}));
    assert_eq!(server.reply().await["id"], "after");
    server.start_call("beaver-delegate", arguments).await;
    tokio::time::timeout(WAIT, arrived(2)).await.unwrap();
    server.end().await;
    let records = home.records();
    assert_eq!(
        records.matches("\"error\":\"cancelled\"").count(),
        2,
        "{records}"
    );
}
