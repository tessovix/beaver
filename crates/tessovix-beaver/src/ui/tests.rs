#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;

use axum::http::header;
use reqwest::{Client, Method, Response};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::guard::is_local_host;
use super::harness::{TempDir, free_port};
use super::manage::Manage;
use super::{
    ADD_PROVIDER_JS, AGENTS_JS, APP_CSS, APP_JS, BREAKDOWN_JS, CATALOG_JS, HEATMAP_JS, HOME_JS,
    INDEX_HTML, MONEY_JS, Machine, PROVIDERS_GRID_JS, PROVIDERS_JS, REPORT_NOTES_JS,
    REPORT_TABLES_JS, RunInfo, SETTINGS_JS, SHELL_CSS, SHELL_JS, parse_listen, router,
    shown_address,
};
use crate::container::Place;
use crate::meter::Source;
use crate::price::Prices;

const SECRET: &str = "SECRET-MARKER-5e0a";
/// Time of each invented line. [`ALL_DAYS`] holds it for ten years.
const LINE_TIME: &str = "2026-11-20T10:00:00Z";
const ALL_DAYS: &str = "days=3650";

fn assistant(id: &str, cwd: &str) -> String {
    let line = json!({
        "type": "assistant", "sessionId": "11112222-3333", "requestId": id,
        "timestamp": LINE_TIME, "cwd": cwd,
        "message": {"id": id, "model": "claude-sonnet-4",
            "content": [{"type": "text", "text": SECRET},
                {"type": "tool_use", "id": format!("t-{id}"), "name": "Bash",
                    "input": {"command": SECRET}}],
            "usage": {"input_tokens": 1000, "output_tokens": 10}}
    });
    format!("{line}\n")
}

fn tool_error(id: &str, cwd: &str) -> String {
    let line = json!({
        "type": "user", "sessionId": "11112222-3333", "timestamp": LINE_TIME, "cwd": cwd,
        "message": {"content": [{"type": "tool_result", "tool_use_id": format!("t-{id}"),
            "is_error": true, "content": SECRET}]}
    });
    format!("{line}\n")
}

/// A running server on a random port, with invented logs of two projects.
struct Server {
    port: u16,
    logs: TempDir,
}

impl Server {
    async fn start() -> Self {
        let logs = TempDir::new();
        let cwd = format!("/w/{SECRET}/alpha");
        let text = [
            assistant("m1", &cwd),
            tool_error("m1", &cwd),
            assistant("m2", "/w/beta"),
        ]
        .concat();
        std::fs::write(logs.0.join("s.jsonl"), text).unwrap();
        let source = Source::new(vec![logs.0.clone()], Prices::default());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // The report routes never read the settings.
        let machine = Machine::system(logs.0.join("settings.json"), Place::Native);
        let run = RunInfo {
            own_port: None,
            start_port: free_port().await,
            proxy_override: None,
            ui_override: None,
        };
        let manage = Arc::new(Manage::new(machine, run, port));
        tokio::spawn(async move { axum::serve(listener, router(source, manage)).await });
        Self { port, logs }
    }

    async fn send(&self, method: Method, path: &str, host: Option<&str>) -> Response {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let mut request = Client::new().request(method, url);
        if let Some(host) = host {
            request = request.header(header::HOST, host);
        }
        request.send().await.unwrap()
    }

    async fn get(&self, path: &str) -> Response {
        self.send(Method::GET, path, None).await
    }

    async fn summary(&self, query: &str) -> Value {
        let response = self.get(&format!("/api/summary?{query}")).await;
        assert_eq!(response.status(), 200, "{query}");
        response.json().await.unwrap()
    }
}

fn assert_security_headers(response: &Response) {
    let headers = response.headers();
    let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.starts_with("default-src 'self';"), "{csp}");
    assert!(!csp.contains("unsafe"), "{csp}");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
}

#[test]
fn listen_address_must_be_loopback() {
    for good in ["127.0.0.1:4001", "127.0.0.1:0", "[::1]:4001"] {
        for container in [false, true] {
            assert!(parse_listen(good, container).is_ok(), "{good}");
        }
    }
    // Only a container can listen on all addresses.
    assert!(parse_listen("0.0.0.0:4001", true).is_ok());
    for bad in [
        "0.0.0.0:4001",
        "[::]:4001",
        "192.168.1.2:4001",
        "127.0.0.2:4001",
        "localhost:4001",
        "127.0.0.1",
        "",
    ] {
        assert!(parse_listen(bad, false).is_err(), "{bad}");
        let container = parse_listen(bad, true);
        assert_eq!(container.is_ok(), bad == "0.0.0.0:4001", "{bad}");
    }
}

#[test]
fn the_printed_address_of_all_addresses_is_local() {
    for (listen, shown) in [
        ("0.0.0.0:4001", "127.0.0.1:4001"),
        ("127.0.0.1:4001", "127.0.0.1:4001"),
        ("[::1]:4001", "[::1]:4001"),
    ] {
        let address = shown_address(listen.parse().unwrap());
        assert_eq!(address.to_string(), shown);
    }
}

#[test]
fn host_must_be_a_local_name_with_the_port() {
    for good in ["127.0.0.1:80", "localhost:80", "LocalHost:80", "[::1]:80"] {
        assert!(is_local_host(good, 80), "{good}");
    }
    for bad in [
        "127.0.0.1",
        "localhost:81",
        "localhost:080",
        "evil.example:80",
        "127.0.0.1.evil.example:80",
        "localhost.evil.example:80",
        "::1:80",
        "",
    ] {
        assert!(!is_local_host(bad, 80), "{bad}");
    }
}

#[tokio::test]
async fn page_and_files_have_the_security_headers() {
    let server = Server::start().await;
    for (path, kind) in [
        ("/", "text/html"),
        ("/app.css", "text/css"),
        ("/app.js", "text/javascript"),
        ("/report-tables.js", "text/javascript"),
        ("/report-notes.js", "text/javascript"),
        ("/heatmap.js", "text/javascript"),
        ("/breakdown.js", "text/javascript"),
        ("/agents.js", "text/javascript"),
        ("/settings.js", "text/javascript"),
        ("/providers.js", "text/javascript"),
        ("/catalog.js", "text/javascript"),
        ("/rotation.js", "text/javascript"),
        ("/models.js", "text/javascript"),
        ("/money.js", "text/javascript"),
        ("/shell.css", "text/css"),
        ("/shell.js", "text/javascript"),
        ("/home.js", "text/javascript"),
        ("/add-provider.js", "text/javascript"),
        ("/providers-grid.js", "text/javascript"),
    ] {
        let response = server.get(path).await;
        assert_eq!(response.status(), 200, "{path}");
        assert_security_headers(&response);
        let content_type = response.headers()[header::CONTENT_TYPE].to_str().unwrap();
        assert!(content_type.starts_with(kind), "{path}: {content_type}");
    }
}

#[tokio::test]
async fn refuses_a_foreign_host_and_other_methods() {
    let server = Server::start().await;
    let foreign = format!("evil.example:{}", server.port);
    for path in ["/", "/api/summary", "/nothing"] {
        let response = server.send(Method::GET, path, Some(&foreign)).await;
        assert_eq!(response.status(), 403, "{path}");
        assert_security_headers(&response);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "invalid_request_error");
    }
    for method in [Method::POST, Method::OPTIONS, Method::HEAD, Method::DELETE] {
        let response = server.send(method.clone(), "/api/summary", None).await;
        assert_eq!(response.status(), 405, "{method}");
        assert_security_headers(&response);
    }
    let local = format!("localhost:{}", server.port);
    let response = server.send(Method::GET, "/", Some(&local)).await;
    assert_eq!(response.status(), 200);
    let missing = server.get("/nothing").await;
    assert_eq!(missing.status(), 404);
    assert_security_headers(&missing);
}

#[tokio::test]
async fn query_values_have_limits() {
    let server = Server::start().await;
    let long = format!("project={}", "a".repeat(201));
    for bad in ["days=0", "days=3651", "days=-1", "days=x", "other=1", &long] {
        let response = server.get(&format!("/api/summary?{bad}")).await;
        assert_eq!(response.status(), 400, "{bad}");
        assert_security_headers(&response);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "invalid_request_error", "{bad}");
    }
    let longest = format!("project={}", "a".repeat(200));
    for good in ["", "days=1", ALL_DAYS, "project=", &longest] {
        server.summary(good).await;
    }
}

#[tokio::test]
async fn summary_holds_the_meter_numbers_and_no_content() {
    let server = Server::start().await;
    let response = server.get(&format!("/api/summary?{ALL_DAYS}")).await;
    assert_security_headers(&response);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let text = response.text().await.unwrap();
    assert!(!text.contains(SECRET), "{text}");
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["totals"]["requests"], 2);
    assert_eq!(body["tools"][0]["errors"], 1);
    assert_eq!(body["hours"][0]["requests"], 2);
    let alpha = server.summary(&format!("{ALL_DAYS}&project=alpha")).await;
    assert_eq!(alpha["totals"]["requests"], 1);
}

#[tokio::test]
async fn keeps_the_last_report_for_the_same_query() {
    let server = Server::start().await;
    assert_eq!(server.summary(ALL_DAYS).await["totals"]["requests"], 2);
    std::fs::write(server.logs.0.join("new.jsonl"), assistant("m3", "/w/beta")).unwrap();
    assert_eq!(server.summary(ALL_DAYS).await["totals"]["requests"], 2);
    let other = server.summary(&format!("{ALL_DAYS}&project=beta")).await;
    assert_eq!(other["totals"]["requests"], 2);
    assert_eq!(server.summary(ALL_DAYS).await["totals"]["requests"], 3);
}

#[tokio::test]
async fn an_unreadable_log_directory_gives_no_detail() {
    let server = Server::start().await;
    std::fs::remove_dir_all(&server.logs.0).unwrap();
    let response = server.get("/api/summary").await;
    assert_eq!(response.status(), 500);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["error"]["message"], "cannot read the session logs");
}

#[test]
fn the_page_has_no_inline_code_and_no_remote_file() {
    for forbidden in ["<style", " style=", "<script>", " onclick=", " onload="] {
        assert!(!INDEX_HTML.contains(forbidden), "{forbidden}");
    }
    // The page has one link to another site. It loads no file from there.
    let link = r#"<a href="https://beaver.tessovix.com/terms/""#;
    assert_eq!(INDEX_HTML.matches(link).count(), 1);
    let index = INDEX_HTML.replace(link, "");
    // The add panel has one fixed link to the page where a user makes a key.
    let key_link = r#""https://openrouter.ai/keys""#;
    assert_eq!(ADD_PROVIDER_JS.matches(key_link).count(), 1);
    let add_provider = ADD_PROVIDER_JS.replace(key_link, "");
    let assets = [
        add_provider.as_str(),
        index.as_str(),
        APP_CSS,
        SHELL_CSS,
        APP_JS,
        REPORT_TABLES_JS,
        REPORT_NOTES_JS,
        SHELL_JS,
        HOME_JS,
        PROVIDERS_GRID_JS,
        HEATMAP_JS,
        AGENTS_JS,
        SETTINGS_JS,
        PROVIDERS_JS,
        CATALOG_JS,
        MONEY_JS,
        BREAKDOWN_JS,
    ];
    for asset in assets {
        for forbidden in ["http://", "https://", "@import", "innerHTML"] {
            assert!(!asset.contains(forbidden), "{forbidden}");
        }
    }
}

#[test]
fn every_script_of_the_page_has_a_route_and_each_nav_item_has_a_view() {
    for file in ["shell.css", "shell.js", "home.js", "providers-grid.js"] {
        assert!(INDEX_HTML.contains(&format!("/{file}\"")), "{file}");
    }
    for view in ["home", "providers", "agents", "usage", "settings"] {
        assert!(
            INDEX_HTML.contains(&format!("data-view=\"{view}\"")),
            "{view}"
        );
        assert!(
            INDEX_HTML.contains(&format!("id=\"view-{view}\"")),
            "{view}"
        );
    }
    for tab in ["overview", "money", "breakdown"] {
        assert!(INDEX_HTML.contains(&format!("data-tab=\"{tab}\"")), "{tab}");
        assert!(INDEX_HTML.contains(&format!("id=\"view-{tab}\"")), "{tab}");
    }
}

#[test]
fn the_page_tells_the_user_that_beaver_runs_in_the_terminal() {
    let line = "Beaver runs in the terminal. Close that terminal to stop it.";
    assert!(INDEX_HTML.contains(line));
    for text in [
        "Add provider",
        "Suggested free providers",
        "aria-current=\"page\"",
    ] {
        assert!(INDEX_HTML.contains(text), "{text}");
    }
}

#[test]
fn the_token_note_is_in_settings_and_calm() {
    let note = "Note: Another user of this machine can see the page token.";
    assert!(INDEX_HTML.contains(&format!("<p class=\"hint\">{note}</p>")));
    assert!(!INDEX_HTML.contains("class=\"flag\">Another user"));
}

#[test]
fn the_add_panel_has_the_one_step_form_and_keeps_the_key_private() {
    for text in [
        "id=\"add-choices\"",
        "type=\"password\"",
        "name=\"label\" maxlength=\"64\" value=\"main\"",
        "id=\"add-advanced\"",
        "Add and check",
        "Make a Beaver key",
        "Add another provider",
        "id=\"add-link\"",
        "rel=\"noopener noreferrer\"",
    ] {
        assert!(INDEX_HTML.contains(text), "{text}");
    }
    for text in [
        "Saving the provider…",
        "Saving the key…",
        "Checking the key…",
        "The provider refused the key.",
        "/api/providers/models",
        "remove_provider",
        "SETTLE_MS = 2500",
    ] {
        assert!(ADD_PROVIDER_JS.contains(text), "{text}");
    }
    // The key is not logged, and it is not in a URL or a label.
    for forbidden in [
        "console.",
        "location",
        "setAttribute(\"aria-label\"",
        "title =",
    ] {
        assert!(!ADD_PROVIDER_JS.contains(forbidden), "{forbidden}");
    }
    // The page never selects Responses by itself.
    assert!(!ADD_PROVIDER_JS.contains("\"responses\""));
    assert!(
        ADD_PROVIDER_JS.contains("[\"chat\", \"Chat completions\"], [\"messages\", \"Messages\"]")
    );
}

#[test]
fn home_shows_the_proxy_requests_and_the_success_rate() {
    for text in [
        "through Beaver",
        "no request yet",
        "proxy.failed",
        "agent logs:",
    ] {
        assert!(HOME_JS.contains(text), "{text}");
    }
    assert!(!HOME_JS.contains("Beaver logs no status code"));
}
