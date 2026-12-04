//! A running page with a temporary home, invented settings and a fake start at login.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use reqwest::{Client, Method, RequestBuilder, Response, header};
use serde_json::Value;
use tokio::net::TcpListener;

use super::manage::Manage;
use super::{Machine, RunInfo, router};
use crate::autostart::LoginStart;
use crate::catalog;
use crate::container::Place;
use crate::meter::Source;
use crate::ports::Override;
use crate::price::Prices;
use crate::providers::Store;
use crate::settings::{Settings, settings_path};

pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The start at login of the tests. `None` in `on` means that the system gives no answer.
#[derive(Default)]
pub(super) struct Login {
    pub(super) on: Mutex<Option<bool>>,
    pub(super) calls: Mutex<Vec<bool>>,
    pub(super) fails: Mutex<bool>,
}

struct FakeLogin(Arc<Login>);

impl LoginStart for FakeLogin {
    fn register(&self, on: bool) -> Result<String> {
        if *self.0.fails.lock().unwrap() {
            return Err(anyhow!("INTERNAL-CAUSE"));
        }
        self.0.calls.lock().unwrap().push(on);
        *self.0.on.lock().unwrap() = Some(on);
        Ok("It applies at the next login.".to_owned())
    }

    fn is_enabled(&self) -> Result<bool> {
        self.0
            .on
            .lock()
            .unwrap()
            .ok_or_else(|| anyhow!("no answer"))
    }
}

/// A port with no server.
pub(super) async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

pub(super) struct Rig {
    pub(super) port: u16,
    pub(super) token: String,
    pub(super) home: TempDir,
    pub(super) login: Arc<Login>,
    /// The proxy port of the settings file at the start.
    pub(super) proxy_port: u16,
}

#[derive(Default)]
pub(super) struct Options {
    pub(super) own_port: Option<u16>,
    pub(super) proxy_port: Option<u16>,
    pub(super) no_api_key: bool,
    pub(super) proxy_override: Option<Override>,
    pub(super) ui_override: Option<Override>,
    /// Container mode with these mounted directories of the home.
    pub(super) container: Option<Vec<&'static str>>,
    /// A fake catalog service. Without one, the address has no server.
    pub(super) catalog: Option<catalog::Source>,
}

impl Rig {
    pub(super) async fn start() -> Self {
        Self::with(Options::default()).await
    }

    pub(super) async fn with(options: Options) -> Self {
        let home = TempDir::new();
        // The page takes its port first, so that the proxy cannot get the same port.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let proxy_port = match options.proxy_port.or(options.own_port) {
            Some(port) => port,
            None => free_port().await,
        };
        let path = settings_path(&home.0.join("config/beaver"));
        let settings = Settings {
            port: proxy_port,
            ui_port: port,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        let login = Arc::new(Login::default());
        *login.on.lock().unwrap() = Some(false);
        let user = home.0.to_string_lossy().into_owned();
        let key = (!options.no_api_key).then(|| "sk-ant-api03-test".to_owned());
        let place = options.container.map_or(Place::Native, |mounted| {
            let mounts = mounted.iter().map(|dir| home.0.join(dir)).collect();
            Place::Container { mounts }
        });
        let providers = Store::new(
            &home.0.join("config/beaver"),
            &home.0.join("data/beaver"),
            None,
        );
        let no_service = format!("http://127.0.0.1:{}/v1/latest", free_port().await);
        let catalog = options.catalog.unwrap_or(catalog::Source {
            url: no_service,
            key: catalog::PINNED_KEY,
        });
        let machine = Machine {
            providers: Some(providers),
            catalog,
            data_dir: Some(home.0.join("data/beaver")),
            settings_path: path,
            windows: false,
            env: Box::new(move |name| match name {
                "HOME" => Some(user.clone()),
                "ANTHROPIC_API_KEY" => key.clone(),
                _ => None,
            }),
            login: Box::new(FakeLogin(Arc::clone(&login))),
            place,
        };
        let run = RunInfo {
            own_port: options.own_port,
            start_port: proxy_port,
            proxy_override: options.proxy_override,
            ui_override: options.ui_override,
        };
        let manage = Arc::new(Manage::new(machine, run, port));
        let token = manage.token.reveal().to_owned();
        let source = Source::new(Vec::new(), Prices::default());
        tokio::spawn(async move { axum::serve(listener, router(source, manage)).await });
        Self {
            port,
            token,
            home,
            login,
            proxy_port,
        }
    }

    pub(super) fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub(super) fn settings_file(&self) -> PathBuf {
        settings_path(&self.home.0.join("config/beaver"))
    }

    /// A request with no token and no origin.
    pub(super) fn bare(&self, method: Method, path: &str) -> RequestBuilder {
        Client::new().request(method, format!("{}{path}", self.origin()))
    }

    pub(super) async fn get(&self, path: &str) -> Response {
        let request = self.bare(Method::GET, path);
        let request = request.header("x-beaver-token", &self.token);
        request.send().await.unwrap()
    }

    /// A `POST` as the page sends it.
    pub(super) async fn post(&self, path: &str, body: &Value) -> Response {
        let request = self
            .bare(Method::POST, path)
            .header("x-beaver-token", &self.token)
            .header(header::ORIGIN, self.origin());
        request.json(body).send().await.unwrap()
    }
}

/// Checks the status and the OpenAI error format, and returns the message.
pub(super) async fn error_of(response: Response, status: u16) -> String {
    assert_eq!(response.status(), status);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert!(
        response
            .headers()
            .contains_key(header::CONTENT_SECURITY_POLICY)
    );
    let body: Value = response.json().await.unwrap();
    assert!(body["error"]["type"].is_string(), "{body}");
    body["error"]["message"].as_str().unwrap().to_owned()
}
