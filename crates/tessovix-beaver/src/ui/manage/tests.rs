use reqwest::{Method, header};
use serde_json::{Value, json};

use crate::ui::harness::{Rig, error_of};
use crate::ui::token::Token;

const GET_PATHS: [&str; 4] = [
    "/api/agents",
    "/api/settings",
    "/api/providers",
    "/api/catalog",
];
const POST_PATHS: [&str; 9] = [
    "/api/agents/preview",
    "/api/agents/apply",
    "/api/settings",
    "/api/autostart",
    "/api/providers",
    "/api/providers/beaver-key",
    "/api/providers/models",
    "/api/catalog/refresh",
    "/api/telemetry",
];

/// A body that changes something, if the server accepts the request.
fn body(rig: &Rig, path: &str) -> Value {
    match path {
        "/api/agents/preview" => json!({"agent": "codex", "remove": false}),
        "/api/agents/apply" => json!({
            "agent": "codex", "remove": false, "before": null,
            "after": format!("http://127.0.0.1:{}/v1", rig.proxy_port),
        }),
        "/api/settings" => json!({"port": rig.proxy_port.wrapping_add(1).max(1024)}),
        "/api/providers" => json!({
            "action": "add_provider", "name": "n", "base_url": "https://a.example",
        }),
        "/api/providers/beaver-key" => json!({}),
        "/api/providers/models" => json!({"provider": "p"}),
        "/api/catalog/refresh" => json!({}),
        "/api/telemetry" => json!({"answer": "yes"}),
        _ => json!({"on": true}),
    }
}

fn assert_nothing_changed(rig: &Rig, settings: &str) {
    assert!(!rig.home.0.join(".codex").exists());
    assert!(!rig.home.0.join("config/beaver/providers.json").exists());
    assert!(!rig.home.0.join("data/beaver/catalog.json").exists());
    assert_eq!(
        std::fs::read_to_string(rig.settings_file()).unwrap(),
        settings
    );
    assert!(rig.login.calls.lock().unwrap().is_empty());
}

#[test]
fn a_token_matches_only_itself_and_is_new_each_time() {
    let (one, two) = (Token::new(), Token::new());
    assert_eq!(one.reveal().len(), 64);
    assert!(one.reveal().bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(one.reveal(), two.reveal());
    assert!(one.matches(one.reveal().as_bytes()));
    let short = &one.reveal()[..63];
    let long = format!("{}0", one.reveal());
    for bad in ["", short, &long, two.reveal()] {
        assert!(!one.matches(bad.as_bytes()), "{bad}");
    }
}

#[tokio::test]
async fn each_setup_route_needs_the_token() {
    let rig = Rig::start().await;
    let settings = std::fs::read_to_string(rig.settings_file()).unwrap();
    let wrong = "0".repeat(64);
    let routes = GET_PATHS
        .map(|path| (Method::GET, path))
        .into_iter()
        .chain(POST_PATHS.map(|path| (Method::POST, path)));
    for (method, path) in routes {
        for tokens in [
            vec![],
            vec![wrong.as_str()],
            vec![""],
            vec![rig.token.as_str(), rig.token.as_str()],
        ] {
            let mut request = rig
                .bare(method.clone(), path)
                .header(header::ORIGIN, rig.origin());
            if method == Method::POST {
                request = request.json(&body(&rig, path));
            }
            for token in &tokens {
                request = request.header("x-beaver-token", *token);
            }
            let message = error_of(request.send().await.unwrap(), 401).await;
            assert!(!message.contains(&rig.token), "{message}");
        }
    }
    assert_nothing_changed(&rig, &settings);
    // The report and the files need no token.
    for path in ["/", "/app.js", "/agents.js", "/api/summary"] {
        let response = rig.bare(Method::GET, path).send().await.unwrap();
        assert_ne!(response.status(), 401, "{path}");
    }
}

#[tokio::test]
async fn each_post_needs_the_origin_of_the_page() {
    let rig = Rig::start().await;
    let settings = std::fs::read_to_string(rig.settings_file()).unwrap();
    let own = rig.origin();
    let port = rig.port;
    let foreign = format!("http://evil.example:{port}");
    let tls = format!("https://127.0.0.1:{port}");
    let other_name = format!("http://localhost:{port}");
    let slash = format!("{own}/");
    for path in POST_PATHS {
        for origins in [
            vec![],
            vec!["null"],
            vec![foreign.as_str()],
            vec![tls.as_str()],
            vec![other_name.as_str()],
            vec![slash.as_str()],
            vec![own.as_str(), own.as_str()],
            vec![own.as_str(), foreign.as_str()],
        ] {
            let mut request = rig
                .bare(Method::POST, path)
                .header("x-beaver-token", &rig.token)
                .json(&body(&rig, path));
            for origin in &origins {
                request = request.header(header::ORIGIN, *origin);
            }
            let message = error_of(request.send().await.unwrap(), 403).await;
            assert!(message.contains("Origin"), "{path} {origins:?}");
        }
    }
    assert_nothing_changed(&rig, &settings);
    // The origin must agree with the `Host` header, whatever local name it is.
    let request = rig
        .bare(Method::POST, "/api/agents/preview")
        .header("x-beaver-token", &rig.token)
        .header(header::HOST, format!("localhost:{port}"))
        .header(header::ORIGIN, &other_name)
        .json(&body(&rig, "/api/agents/preview"));
    assert_eq!(request.send().await.unwrap().status(), 200);
}

#[tokio::test]
async fn a_foreign_host_is_refused_also_with_the_token() {
    let rig = Rig::start().await;
    let settings = std::fs::read_to_string(rig.settings_file()).unwrap();
    let host = format!("evil.example:{}", rig.port);
    for path in POST_PATHS {
        let request = rig
            .bare(Method::POST, path)
            .header("x-beaver-token", &rig.token)
            .header(header::HOST, &host)
            .header(header::ORIGIN, format!("http://{host}"))
            .json(&body(&rig, path));
        let message = error_of(request.send().await.unwrap(), 403).await;
        assert!(message.contains("Host"), "{path}");
    }
    assert_nothing_changed(&rig, &settings);
}

#[tokio::test]
async fn a_wrong_method_gives_405_in_the_error_format() {
    let rig = Rig::start().await;
    for (method, path) in [
        (Method::GET, "/api/agents/preview"),
        (Method::GET, "/api/agents/apply"),
        (Method::GET, "/api/autostart"),
        (Method::POST, "/api/agents"),
        (Method::POST, "/"),
        (Method::POST, "/nothing"),
        (Method::PUT, "/api/settings"),
        (Method::DELETE, "/api/agents"),
        (Method::OPTIONS, "/api/autostart"),
    ] {
        let request = rig
            .bare(method.clone(), path)
            .header("x-beaver-token", &rig.token)
            .header(header::ORIGIN, rig.origin());
        error_of(request.send().await.unwrap(), 405).await;
    }
}

#[tokio::test]
async fn a_bad_body_gives_the_error_format() {
    let rig = Rig::start().await;
    let settings = std::fs::read_to_string(rig.settings_file()).unwrap();
    let large = format!("{{\"on\": true{}}}", " ".repeat(16 * 1024));
    for path in POST_PATHS {
        for (kind, text, status) in [
            ("application/json", large.as_str(), 413),
            ("text/plain", "{\"on\": true}", 415),
            ("application/json", "{ SECRET", 400),
            ("application/json", "{\"SECRET\": 1}", 422),
        ] {
            let request = rig
                .bare(Method::POST, path)
                .header("x-beaver-token", &rig.token)
                .header(header::ORIGIN, rig.origin())
                .header(header::CONTENT_TYPE, kind)
                .body(text.to_owned());
            let message = error_of(request.send().await.unwrap(), status).await;
            assert!(!message.contains("SECRET"), "{path}: {message}");
        }
    }
    assert_nothing_changed(&rig, &settings);
}
