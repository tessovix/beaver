//! A proxy with a saved provider, a default provider, and a local engine. Each one is a fake.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::IntoResponse;
use reqwest::Method;
use serde_json::{Value, json};
use tessovix_beaver::price::Prices;
use tessovix_beaver::profile::spawn_writer;
use tessovix_beaver::providers::{Change, Snapshot, Store};
use tessovix_beaver::serve::{LocalBackend, ServeConfig, router, watch_providers};
use tokio::sync::watch;

pub const PROVIDER_KEY: &str = "sk-saved-invented-0123456789";
pub const CLIENT_KEY: &str = "sk-client-invented";
const LOCAL_MODEL: &str = "my-local-model";
const EVERY: Duration = Duration::from_millis(10);

async fn spawn(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

/// One request that a fake server got.
#[derive(Clone)]
pub struct Seen {
    pub path: String,
    pub headers: HeaderMap,
}

impl Seen {
    /// Each value of one header.
    pub fn all(&self, name: &str) -> Vec<String> {
        let values = self.headers.get_all(name).iter();
        values.map(|v| v.to_str().unwrap().to_owned()).collect()
    }
}

/// A server that records each request, on any path.
pub struct Server {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    redirect: Arc<Mutex<Option<String>>>,
    #[allow(dead_code, reason = "only one test file changes the reply")]
    reply: Arc<Mutex<String>>,
}

impl Server {
    pub async fn start() -> Self {
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let redirect: Arc<Mutex<Option<String>>> = Arc::default();
        let (log, to) = (Arc::clone(&seen), Arc::clone(&redirect));
        let usage = r#"{"usage":{"input_tokens":1000}}"#.to_owned();
        let reply = Arc::new(Mutex::new(usage));
        let next = Arc::clone(&reply);
        let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
            let path = uri.to_string();
            // The health probe of Beaver is not a request of the test.
            if uri.path() != "/_beaver/health" {
                log.lock().unwrap().push(Seen { path, headers });
            }
            let to = to.lock().unwrap().clone();
            let body = next.lock().unwrap().clone();
            async move {
                match to {
                    Some(to) => {
                        let status = StatusCode::TEMPORARY_REDIRECT;
                        (status, [(header::LOCATION, to)]).into_response()
                    }
                    None => body.into_response(),
                }
            }
        });
        Self {
            url: spawn(app).await,
            seen,
            redirect,
            reply,
        }
    }

    /// Changes the body of each next reply.
    #[allow(dead_code, reason = "only one test file changes the reply")]
    pub fn reply_with(&self, body: &str) {
        body.clone_into(&mut self.reply.lock().unwrap());
    }

    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub fn last(&self) -> Seen {
        self.seen.lock().unwrap().last().unwrap().clone()
    }

    pub fn redirect_to(&self, to: String) {
        *self.redirect.lock().unwrap() = Some(to);
    }
}

pub struct Rig {
    proxy: String,
    pub home: PathBuf,
    pub provider: Server,
    pub default: Server,
    pub engine: Server,
    pub beaver: String,
    watcher: watch::Receiver<Arc<Snapshot>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.home).ok();
    }
}

fn store_in(home: &std::path::Path) -> Store {
    Store::new(&home.join("config"), &home.join("data"), None)
}

fn apply(store: &Store, change: Value) {
    let change: Change = serde_json::from_value(change).unwrap();
    store.change(change).unwrap();
}

impl Rig {
    pub async fn start() -> Self {
        Self::with(None, None).await
    }

    pub async fn with_anthropic_base(base: &str) -> Self {
        Self::with(Some(base), None).await
    }

    pub async fn with_openai_base(base: &str) -> Self {
        Self::with(None, Some(base)).await
    }

    /// The provider is selected for each API. A given base replaces the default provider.
    async fn with(anthropic: Option<&str>, openai: Option<&str>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let home = std::env::temp_dir().join(format!("beaver-prov-{}", uuid::Uuid::new_v4()));
        let provider = Server::start().await;
        let default = Server::start().await;
        let engine = Server::start().await;
        let store = store_in(&home);
        let base = format!("{}/base/", provider.url);
        apply(
            &store,
            json!({"action": "add_provider", "name": "fake", "base_url": base}),
        );
        let id = store.read().unwrap().unwrap().providers[0].id.clone();
        apply(
            &store,
            json!({"action": "add_key", "provider": id, "name": "main", "key": PROVIDER_KEY}),
        );
        for api in ["chat", "messages", "responses"] {
            apply(
                &store,
                json!({"action": "select", "api": api, "provider": id}),
            );
        }
        let beaver = store.new_beaver_key().unwrap();
        let watcher = watch_providers(Some(store), EVERY);
        let local = LocalBackend::new(&engine.url, LOCAL_MODEL).unwrap();
        let cfg = ServeConfig {
            anthropic_base: anthropic.unwrap_or(&default.url).to_owned(),
            openai_base: openai.unwrap_or(&default.url).to_owned(),
            salt: "salt".into(),
            prices: Prices::default(),
            rows: spawn_writer(&home.join("profile.jsonl")).unwrap(),
            local: watch::channel(Some(local)).1,
            providers: watcher.clone(),
            listen_port: address.port(),
            key_store: Some(Arc::new(store_in(&home))),
        };
        let app = router(cfg).unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            proxy: format!("http://{address}"),
            home,
            provider,
            default,
            engine,
            beaver,
            watcher,
        }
    }

    pub fn store(&self) -> Store {
        store_in(&self.home)
    }

    pub fn change(&self, change: Value) {
        apply(&self.store(), change);
    }

    pub fn provider_id(&self) -> String {
        self.store().read().unwrap().unwrap().providers[0]
            .id
            .clone()
    }

    /// Changes the header of the Messages API. The address stays, so the key stays.
    pub fn update_provider(&self, auth: &str) {
        let file = self.store().read().unwrap().unwrap();
        let provider = &file.providers[0];
        self.change(
            json!({"action": "update_provider", "id": provider.id, "name": provider.name,
                "base_url": provider.base_url, "messages_auth": auth}),
        );
    }

    /// The port of the proxy.
    pub fn port(&self) -> u16 {
        let (_, port) = self.proxy.rsplit_once(':').unwrap();
        port.parse().unwrap()
    }

    /// Gives the provider a new base address. That removes its key, so it saves the key again.
    pub fn point_at(&self, base: &str) {
        let id = self.provider_id();
        self.change(
            json!({"action": "update_provider", "id": id, "name": "fake", "base_url": base,
                "messages_auth": "x-api-key"}),
        );
        self.change(
            json!({"action": "add_key", "provider": id, "name": "main", "key": PROVIDER_KEY}),
        );
    }

    /// Waits until the proxy has the new files. Call it one time in a test, after the changes.
    pub async fn settle(&self) {
        // This clone has seen only the state of the start.
        let mut watcher = self.watcher.clone();
        let first = tokio::time::timeout(Duration::from_secs(5), watcher.changed());
        first.await.unwrap().unwrap();
        let quiet = Duration::from_millis(100);
        while tokio::time::timeout(quiet, watcher.changed()).await.is_ok() {}
    }

    /// The requests that left the proxy.
    pub fn total(&self) -> usize {
        self.provider.count() + self.default.count() + self.engine.count()
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        model: &str,
        headers: &[(&str, &str)],
    ) -> (u16, Value) {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let mut request = client
            .request(method, format!("{}{path}?x=1", self.proxy))
            .json(&json!({"model": model, "messages": [{"role": "user", "content": "hi"}]}));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let text = response.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub async fn send(&self, method: Method, path: &str, headers: &[(&str, &str)]) -> (u16, Value) {
        self.request(method, path, "some-model", headers).await
    }

    pub async fn post(&self, path: &str, headers: &[(&str, &str)]) -> (u16, Value) {
        self.send(Method::POST, path, headers).await
    }

    pub async fn model(&self, path: &str, model: &str, headers: &[(&str, &str)]) -> (u16, Value) {
        self.request(Method::POST, path, model, headers).await
    }

    pub async fn local_model(&self, headers: &[(&str, &str)]) -> (u16, Value) {
        self.model("/v1/messages", LOCAL_MODEL, headers).await
    }

    /// Waits for `rows` profile rows, then returns the full file.
    pub async fn profile_text(&self, rows: usize) -> String {
        let path = self.home.join("profile.jsonl");
        for _ in 0..500 {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if text.matches('\n').count() >= rows {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no profile rows");
    }
}
