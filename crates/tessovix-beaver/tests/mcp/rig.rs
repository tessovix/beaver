//! A temporary home, a fake provider on this machine, and the program.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use tessovix_beaver::providers::{Change, Store};
use tokio::sync::mpsc;

pub const KEY: &str = "invented-saved-key-0123456789";
pub const WAIT: Duration = Duration::from_secs(20);

/// One request that the fake provider got.
#[derive(Clone)]
pub struct Seen {
    pub path: String,
    pub authorization: String,
    pub body: Value,
}

/// The fake provider. The model name selects its reply.
#[derive(Clone, Default)]
pub struct Provider(Arc<Mutex<Vec<Seen>>>);

impl Provider {
    pub async fn start(&self) -> String {
        let seen = self.clone();
        let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: Bytes| {
            let seen = seen.clone();
            async move {
                // The health probe of Beaver is not a request of the test.
                if uri.path() == "/_beaver/health" {
                    return StatusCode::NOT_FOUND.into_response();
                }
                let body: Value = serde_json::from_slice(&body).unwrap_or_default();
                let model = body["model"].as_str().unwrap_or_default().to_owned();
                let authorization = headers
                    .get(header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                seen.0.lock().unwrap().push(Seen {
                    path: uri.to_string(),
                    authorization,
                    body,
                });
                match model.as_str() {
                    "slow" => {
                        tokio::time::sleep(Duration::from_secs(600)).await;
                        StatusCode::OK.into_response()
                    }
                    "broken" => {
                        let message = format!("the key {KEY} has no credit");
                        let body = json!({"error": {"message": message}}).to_string();
                        (StatusCode::PAYMENT_REQUIRED, body).into_response()
                    }
                    "busy" => {
                        let body = r#"{"error":{"message":"try later"}}"#;
                        (StatusCode::TOO_MANY_REQUESTS, body).into_response()
                    }
                    "moved" => {
                        let headers = [(header::LOCATION, "/elsewhere")];
                        (StatusCode::TEMPORARY_REDIRECT, headers).into_response()
                    }
                    _ => json!({
                        "choices": [{"message": {"content": format!("done, {KEY}")}}],
                        "usage": {"prompt_tokens": 1000, "completion_tokens": 500},
                    })
                    .to_string()
                    .into_response(),
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    pub fn all(&self) -> Vec<Seen> {
        self.0.lock().unwrap().clone()
    }
}

pub struct Home(pub PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

impl Home {
    pub fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-mcp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("project/src")).unwrap();
        std::fs::write(dir.join("project/src/a.txt"), "file text\n").unwrap();
        std::fs::write(dir.join("project/.env"), "A=1\n").unwrap();
        Self(dir)
    }

    pub fn store(&self) -> Store {
        Store::new(
            &self.0.join("config/beaver"),
            &self.0.join("data/beaver"),
            None,
        )
    }

    pub fn change(&self, change: Value) {
        let change: Change = serde_json::from_value(change).unwrap();
        self.store().change(change).unwrap();
    }

    /// A provider with one key, with delegation off. Returns its id.
    pub fn provider(&self, base: &str) -> String {
        self.change(json!({"action": "add_provider", "name": "Fake", "base_url": base}));
        let id = self.store().read().unwrap().unwrap().providers[0]
            .id
            .clone();
        self.change(json!({"action": "add_key", "provider": id, "name": "main", "key": KEY}));
        id
    }

    pub fn allow(&self, id: &str) {
        self.change(json!({"action": "set_delegate", "id": id, "delegate": true}));
    }

    /// A model list from this moment, with a free and a paid model.
    pub fn models(&self, id: &str, base: &str) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let now = u64::try_from(now).unwrap();
        let model = |free: bool, input: f64| {
            json!({"free": free, "input": input, "output": input * 2.0,
                "cache_read": null, "cache_write": null})
        };
        let list = json!({"providers": {id: {"base_url": base, "attempted_ms": now,
            "fetched_ms": now, "error": null,
            "models": {"good": model(false, 3.0), "gift": model(true, 0.0)}}}});
        std::fs::write(self.0.join("data/beaver/models.json"), list.to_string()).unwrap();
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_beaver"));
        command
            .env("HOME", &self.0)
            .env("USERPROFILE", &self.0)
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("APPDATA", self.0.join("config"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("LOCALAPPDATA", self.0.join("data"))
            .env("CLAUDE_PROJECT_DIR", self.0.join("project"))
            .env_remove("BEAVER_MASTER_KEY")
            .env_remove("BEAVER_PORT")
            .env_remove("RUST_LOG")
            .current_dir(&self.0);
        command
    }

    pub fn records(&self) -> String {
        let path = self.0.join("data/beaver/delegations.jsonl");
        std::fs::read_to_string(path).unwrap_or_default()
    }
}

/// The program. A drop stops it.
pub struct Server {
    child: Child,
    input: Option<ChildStdin>,
    output: mpsc::UnboundedReceiver<String>,
    next: u64,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

impl Server {
    pub fn start(home: &Home) -> Self {
        let mut child = home
            .command()
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (sender, output) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            output,
            next: 0,
        }
    }

    pub fn send(&mut self, message: &Value) {
        writeln!(self.input.as_mut().unwrap(), "{message}").unwrap();
    }

    pub async fn reply(&mut self) -> Value {
        let line = tokio::time::timeout(WAIT, self.output.recv()).await;
        // Standard output holds only JSON.
        serde_json::from_str(&line.unwrap().unwrap()).unwrap()
    }

    pub async fn start_call(&mut self, name: &str, arguments: Value) -> u64 {
        self.next += 1;
        let message = json!({"jsonrpc": "2.0", "id": self.next, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        self.send(&message);
        self.next
    }

    /// The text of the result, and `isError`.
    pub async fn call(&mut self, name: &str, arguments: Value) -> (String, bool) {
        let id = self.start_call(name, arguments).await;
        let reply = self.reply().await;
        assert_eq!(reply["id"], id, "{reply}");
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        (text.to_owned(), reply["result"]["isError"] == true)
    }

    /// Closes the input. The program must stop.
    pub async fn end(mut self) {
        self.input = None;
        let stopped = async {
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    break status;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let status = tokio::time::timeout(WAIT, stopped).await.unwrap();
        assert!(status.success());
        assert_eq!(self.output.recv().await, None);
    }
}

pub fn id_of(text: &str) -> String {
    let line = text.lines().next().unwrap();
    line.strip_prefix("Delegation id: ").unwrap().to_owned()
}
