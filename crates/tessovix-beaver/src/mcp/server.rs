//! The loop of the server: standard input and output, and the calls that run at the same time.

use std::collections::HashMap;
use std::future::Future;
use std::io::{self, BufRead, Read as _, Write as _};
use std::sync::Arc;

use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, Id, JoinSet};

use super::{
    Action, INTERNAL_ERROR, INVALID_REQUEST, PARSE_ERROR, failure, handle, tool_list, tool_reply,
    tools,
};
use crate::delegate::Context;

#[cfg(test)]
mod tests;

/// The longest input line.
const MAX_LINE: usize = 1024 * 1024;
/// The most calls that run at the same time.
const MAX_CALLS: usize = 16;
const QUEUE: usize = 16;

/// One line of the input.
#[derive(Debug, PartialEq)]
enum Input {
    Line(Vec<u8>),
    /// A line over the limit. Its content is gone.
    TooLong,
}

/// The next line without its end. `None` at the end of the input.
fn read_line(reader: &mut impl BufRead, limit: usize) -> io::Result<Option<Input>> {
    let mut line = Vec::new();
    let most = limit as u64 + 1;
    reader.by_ref().take(most).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    } else if line.len() > limit {
        // Drop the rest of the line, with no large buffer.
        loop {
            let part = reader.fill_buf()?;
            if part.is_empty() {
                break;
            }
            let end = part.iter().position(|b| *b == b'\n');
            let used = end.map_or(part.len(), |at| at + 1);
            reader.consume(used);
            if end.is_some() {
                break;
            }
        }
        return Ok(Some(Input::TooLong));
    }
    Ok(Some(Input::Line(line)))
}

/// A call that runs.
struct Running {
    id: Value,
    task: AbortHandle,
}

/// Reads each line, and sends each reply. `call` runs one tool. `has_provider` tells if a
/// provider is saved, each time that the client asks for the tool list. It returns at the end of
/// the input, and stops the calls that still run.
async fn serve<F, Fut, P>(
    mut input: mpsc::Receiver<Input>,
    output: mpsc::Sender<String>,
    has_provider: P,
    call: F,
) where
    P: Fn() -> bool,
    F: Fn(String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>> + Send + 'static,
{
    let mut calls = JoinSet::new();
    // The key is the JSON text of the request id.
    let mut running: HashMap<String, Running> = HashMap::new();
    loop {
        let reply = tokio::select! {
            line = input.recv() => {
                let Some(line) = line else { break };
                let action = match line {
                    Input::Line(line) => handle(&line),
                    Input::TooLong => Action::Reply(failure(
                        &Value::Null,
                        PARSE_ERROR,
                        "the line is longer than 1 MiB",
                    )),
                };
                match action {
                    Action::Reply(reply) => Some(reply),
                    Action::List(id) => Some(tool_list(&id, has_provider())),
                    Action::Nothing => None,
                    Action::Cancel(id) => {
                        if let Some(old) = running.remove(&id.to_string()) {
                            old.task.abort();
                        }
                        None
                    }
                    Action::Call { id, name, arguments } => {
                        let key = id.to_string();
                        if running.contains_key(&key) {
                            let message = "a call with this id runs";
                            Some(failure(&id, INVALID_REQUEST, message))
                        } else if running.len() >= MAX_CALLS {
                            let message = "too many calls run at the same time";
                            Some(tool_reply(&id, Err(message.to_owned())))
                        } else {
                            let task = calls.spawn(call(name, arguments));
                            running.insert(key, Running { id, task });
                            None
                        }
                    }
                }
            }
            Some(done) = calls.join_next_with_id() => {
                let (task, outcome): (Id, _) = match done {
                    Ok((task, outcome)) => (task, Some(outcome)),
                    Err(error) => (error.id(), None),
                };
                // A cancelled call is not in the map, so it gets no reply.
                let key = running
                    .iter()
                    .find(|(_, one)| one.task.id() == task)
                    .map(|(key, _)| key.clone());
                key.and_then(|key| running.remove(&key)).map(|one| match outcome {
                    Some(outcome) => tool_reply(&one.id, outcome),
                    None => failure(&one.id, INTERNAL_ERROR, "the call stopped"),
                })
            }
        };
        if let Some(reply) = reply
            && output.send(reply.to_string()).await.is_err()
        {
            break;
        }
    }
    calls.shutdown().await;
}

/// Runs the server on standard input and output. Only JSON goes to standard output.
pub async fn run(context: Context) -> io::Result<()> {
    let (lines, input) = mpsc::channel(QUEUE);
    // A thread of its own: a read of standard input cannot stop.
    std::thread::spawn(move || {
        let mut reader = io::stdin().lock();
        loop {
            match read_line(&mut reader, MAX_LINE) {
                Ok(Some(line)) => {
                    if lines.blocking_send(line).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(%error, "cannot read the input");
                    break;
                }
            }
        }
    });
    let (output, mut replies) = mpsc::channel::<String>(QUEUE);
    let writer = std::thread::spawn(move || -> io::Result<()> {
        let mut out = io::stdout().lock();
        while let Some(reply) = replies.blocking_recv() {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
        Ok(())
    });
    let context = Arc::new(context);
    let listing = Arc::clone(&context);
    serve(
        input,
        output,
        move || tools::has_provider(&listing),
        move |name, arguments| tools::call(Arc::clone(&context), name, arguments),
    )
    .await;
    let written = tokio::task::spawn_blocking(move || writer.join()).await;
    match written {
        Ok(Ok(result)) => result,
        _ => Err(io::Error::other("the output stopped")),
    }
}
