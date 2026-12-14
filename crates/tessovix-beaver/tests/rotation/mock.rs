//! A provider on this machine that replies by the key of each request.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::IntoResponse;

pub const OK: &str = r#"{"usage":{"input_tokens":1000}}"#;
pub const LIST: &str = r#"{"data":[{"id":"some-model","access_tier":"free"}]}"#;

/// One reply of the mock.
#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub header: Option<(&'static str, String)>,
    pub body: String,
}

pub fn status(status: u16) -> Reply {
    Reply {
        status,
        header: None,
        body: format!("reply {status}"),
    }
}

/// One request that the mock got.
#[derive(Clone)]
pub struct Got {
    /// The key, from either header.
    pub key: String,
    pub headers: HeaderMap,
    pub body: Bytes,
}

#[derive(Default)]
struct State {
    /// The next replies of a key. The last one stays. A key with none gets 200.
    replies: HashMap<String, VecDeque<Reply>>,
    got: Vec<Got>,
}

#[derive(Clone, Default)]
pub struct Mock {
    state: Arc<Mutex<State>>,
}

impl Mock {
    pub async fn start(&self) -> String {
        let state = Arc::clone(&self.state);
        let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: Bytes| {
            let value = |name| headers.get(name).and_then(|v| v.to_str().ok());
            let bearer = value("authorization").and_then(|v| v.strip_prefix("Bearer "));
            let key = bearer.or_else(|| value("x-api-key")).unwrap_or_default();
            let key = key.to_owned();
            let mut state = state.lock().unwrap();
            // The health probe of Beaver is not a request of the test.
            let reply = if uri.path() == "/_beaver/health" {
                status(404)
            } else if uri.path() == "/v1/models" {
                Reply {
                    body: LIST.to_owned(),
                    ..status(200)
                }
            } else {
                state.got.push(Got {
                    key: key.clone(),
                    headers,
                    body,
                });
                let queue = state.replies.get_mut(&key);
                let next = queue.and_then(|queue| {
                    if queue.len() > 1 {
                        queue.pop_front()
                    } else {
                        queue.front().cloned()
                    }
                });
                next.unwrap_or_else(|| Reply {
                    body: OK.to_owned(),
                    ..status(200)
                })
            };
            async move {
                let code = StatusCode::from_u16(reply.status).unwrap();
                let mut response = (code, reply.body).into_response();
                response
                    .headers_mut()
                    .insert("x-mock", header::HeaderValue::from_static("yes"));
                if let Some((name, value)) = reply.header {
                    response.headers_mut().insert(name, value.parse().unwrap());
                }
                response
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn script(&self, key: &str, replies: impl IntoIterator<Item = Reply>) {
        let replies = replies.into_iter().collect();
        self.state().replies.insert(key.to_owned(), replies);
    }

    /// The requests after the last call of this function.
    pub fn take(&self) -> Vec<Got> {
        std::mem::take(&mut self.state().got)
    }

    /// The keys of [`Mock::take`].
    pub fn keys(&self) -> Vec<String> {
        self.take().into_iter().map(|got| got.key).collect()
    }
}
