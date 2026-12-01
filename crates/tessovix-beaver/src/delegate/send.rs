//! One chat completions request to a saved provider. It follows the rules of the proxy: no
//! redirect, and no system proxy for an `http` loopback address.

use std::time::Duration;

use reqwest::{Response, header};
use serde_json::Value;

use super::prompt::safe_error;
use crate::providers::Upstream;
use crate::serve::client_builder;
use crate::usage::{Usage, parse_value};

/// The longest time of one request, with its reply.
pub(super) const TIMEOUT: Duration = Duration::from_secs(600);
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
const MAX_ERROR_BYTES: usize = 64 * 1024;

/// Why a request gave no reply. No message holds a key.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    /// The HTTP client cannot start.
    #[error("the HTTP client cannot start")]
    Client,
    /// The time limit passed.
    #[error("the provider did not reply in 10 minutes")]
    Timeout,
    /// No connection, or the reply stopped.
    #[error("Beaver cannot get a reply from the provider")]
    Unreachable,
    /// The reply is a redirect.
    #[error("the provider sent a redirect")]
    Redirect,
    /// The status is not a success.
    #[error("the provider replied with status {status}{}", detail(.message))]
    Status {
        /// The HTTP status.
        status: u16,
        /// A safe part of the error message.
        message: Option<String>,
    },
    /// The reply is over the limit.
    #[error("the reply is larger than 4 MiB")]
    TooLarge,
    /// The reply is not a chat completion.
    #[error("the reply is not a chat completion")]
    NotAReply,
    /// The model gave no text.
    #[error("the model gave no text. A larger max_output_tokens can help")]
    Empty,
}

fn detail(message: &Option<String>) -> String {
    message
        .as_ref()
        .map_or_else(String::new, |message| format!(": {message}"))
}

impl SendError {
    /// A short name for the record.
    pub(super) fn kind(&self) -> String {
        match self {
            Self::Client => "client".to_owned(),
            Self::Timeout => "timeout".to_owned(),
            Self::Unreachable => "unreachable".to_owned(),
            Self::Redirect => "redirect".to_owned(),
            Self::Status { status, .. } => format!("http_{status}"),
            Self::TooLarge => "too_large".to_owned(),
            Self::NotAReply => "not_a_reply".to_owned(),
            Self::Empty => "empty_reply".to_owned(),
        }
    }
}

fn transport(error: reqwest::Error) -> SendError {
    if error.is_timeout() {
        SendError::Timeout
    } else {
        SendError::Unreachable
    }
}

/// The body of the reply, if it is not larger than `limit`.
async fn limited(mut response: Response, limit: usize) -> Result<Vec<u8>, SendError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if body.len() + chunk.len() > limit {
            return Err(SendError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The text of the first choice: a string, or a list of text parts.
fn reply_text(reply: &Value) -> Result<String, SendError> {
    let message = reply.pointer("/choices/0/message");
    let content = message.ok_or(SendError::NotAReply)?.get("content");
    let text = match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect(),
        _ => String::new(),
    };
    if text.trim().is_empty() {
        return Err(SendError::Empty);
    }
    Ok(text)
}

async fn request(
    upstream: &Upstream,
    body: &Value,
    keys: &[String],
    timeout: Duration,
) -> Result<Value, SendError> {
    let mut builder = client_builder().timeout(timeout);
    if upstream.direct {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|_| SendError::Client)?;
    let (name, value) = &upstream.auth;
    let response = client
        .post(format!("{}/v1/chat/completions", upstream.base))
        .header(name, value)
        .header(header::ACCEPT, "application/json")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::USER_AGENT, "beaver")
        .json(body)
        .send()
        .await
        .map_err(transport)?;
    let status = response.status();
    if status.is_redirection() {
        return Err(SendError::Redirect);
    }
    if !status.is_success() {
        // A body that Beaver cannot read leaves the status alone.
        let body = limited(response, MAX_ERROR_BYTES).await.unwrap_or_default();
        let message = safe_error(&body, keys);
        let status = status.as_u16();
        return Err(SendError::Status { status, message });
    }
    let body = limited(response, MAX_REPLY_BYTES).await?;
    serde_json::from_slice(&body).map_err(|_| SendError::NotAReply)
}

/// Sends `body`. Returns the usage that the reply shows, and the text or the error.
pub(super) async fn send(
    upstream: &Upstream,
    body: &Value,
    keys: &[String],
    timeout: Duration,
) -> (Usage, Result<String, SendError>) {
    match request(upstream, body, keys, timeout).await {
        // A reply with no text still has a cost.
        Ok(reply) => (parse_value(&reply), reply_text(&reply)),
        Err(error) => (Usage::default(), Err(error)),
    }
}
