#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

use super::{Input, MAX_CALLS, read_line, serve};

#[test]
fn a_line_over_the_limit_is_dropped_and_the_next_line_stays() {
    let text = b"12345678\n123456789\nabc\n\nlast";
    let mut reader = &text[..];
    let mut next = || read_line(&mut reader, 8).unwrap();
    assert_eq!(next(), Some(Input::Line(b"12345678".to_vec())));
    assert_eq!(next(), Some(Input::TooLong));
    assert_eq!(next(), Some(Input::Line(b"abc".to_vec())));
    assert_eq!(next(), Some(Input::Line(Vec::new())));
    assert_eq!(next(), Some(Input::Line(b"last".to_vec())));
    assert_eq!(next(), None);
    let long = vec![b'x'; 100];
    let mut reader = long.as_slice();
    assert_eq!(read_line(&mut reader, 8).unwrap(), Some(Input::TooLong));
    assert_eq!(read_line(&mut reader, 8).unwrap(), None);
}

struct Client {
    input: mpsc::Sender<Input>,
    output: mpsc::Receiver<String>,
    release: Arc<Notify>,
    server: tokio::task::JoinHandle<()>,
}

/// A server whose tool "slow" waits for `release`.
fn start() -> Client {
    let (input, lines) = mpsc::channel(64);
    let (replies, output) = mpsc::channel(64);
    let release = Arc::new(Notify::new());
    let wait = Arc::clone(&release);
    let server = tokio::spawn(serve(
        lines,
        replies,
        || true,
        move |name, arguments| {
            let wait = Arc::clone(&wait);
            async move {
                if arguments["slow"] == true {
                    wait.notified().await;
                }
                if arguments["fail"] == true {
                    Err(format!("{name} failed"))
                } else {
                    Ok(name)
                }
            }
        },
    ));
    Client {
        input,
        output,
        release,
        server,
    }
}

impl Client {
    async fn send(&self, message: Value) {
        let line = message.to_string().into_bytes();
        self.input.send(Input::Line(line)).await.unwrap();
    }

    async fn call(&self, id: u64, arguments: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "beaver-models", "arguments": arguments}}))
            .await;
    }

    async fn next(&mut self) -> Value {
        let wait = tokio::time::timeout(Duration::from_secs(5), self.output.recv());
        serde_json::from_str(&wait.await.unwrap().unwrap()).unwrap()
    }
}

#[tokio::test]
async fn calls_run_at_the_same_time_and_a_failure_is_a_result() {
    let mut client = start();
    client.call(1, json!({"slow": true})).await;
    client.call(2, json!({"fail": true})).await;
    let second = client.next().await;
    assert_eq!(second["id"], 2);
    assert_eq!(second["result"]["isError"], true);
    assert_eq!(
        second["result"]["content"][0]["text"],
        "beaver-models failed"
    );
    client.release.notify_one();
    let first = client.next().await;
    assert_eq!(
        (&first["id"], &first["result"]["isError"]),
        (&json!(1), &json!(false))
    );
}

#[tokio::test]
async fn a_cancelled_call_stops_and_gets_no_reply() {
    let mut client = start();
    client.call(1, json!({"slow": true})).await;
    client
        .send(
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": 1}}),
        )
        .await;
    client.release.notify_waiters();
    client
        .send(json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}))
        .await;
    assert_eq!(client.next().await["id"], 2);
    client.input.send(Input::TooLong).await.unwrap();
    let long = client.next().await;
    assert_eq!(
        (&long["id"], &long["error"]["code"]),
        (&Value::Null, &json!(-32700))
    );
}

#[tokio::test]
async fn a_repeated_id_and_too_many_calls_are_refused() {
    let mut client = start();
    client.call(1, json!({"slow": true})).await;
    client.call(1, json!({})).await;
    assert_eq!(client.next().await["error"]["code"], -32600);
    for id in 2..=MAX_CALLS as u64 {
        client.call(id, json!({"slow": true})).await;
    }
    client.call(1000, json!({})).await;
    let refused = client.next().await;
    assert_eq!(
        (&refused["id"], &refused["result"]["isError"]),
        (&json!(1000), &json!(true))
    );
}

#[tokio::test]
async fn the_end_of_the_input_stops_the_server_and_its_calls() {
    let mut client = start();
    client.call(1, json!({"slow": true})).await;
    let Client {
        input,
        mut output,
        server,
        release,
    } = client;
    drop(input);
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.recv().await, None);
    // The stopped call holds no part of the server.
    assert_eq!(Arc::strong_count(&release), 1);
    client = start();
    client
        .send(json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}))
        .await;
    assert_eq!(client.next().await["id"], 3);
}
