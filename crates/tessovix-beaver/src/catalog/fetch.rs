//! One request for the catalog: no credential, no redirect.

use std::time::Duration;

use reqwest::{Response, header};

use super::MAX_BODY_BYTES;
use crate::serve::client_builder;

#[cfg(test)]
mod tests;

/// The longest time of one request, with its reply.
pub const TIMEOUT: Duration = Duration::from_secs(30);
const SIGNATURE_HEADER: &str = "x-catalog-signature";

/// A reply that is not checked yet.
#[derive(Debug)]
pub struct Reply {
    /// The body, as received.
    pub body: Vec<u8>,
    /// The signature header. `None` if it does not occur exactly one time as text.
    pub signature: Option<String>,
}

/// Why a request gave no reply. No message holds text of the service.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum FetchError {
    /// No connection, or the reply stopped.
    #[error("Beaver cannot get a reply from the catalog service")]
    Unreachable,
    /// The time limit passed.
    #[error("the catalog service did not reply in time")]
    Timeout,
    /// The reply is a redirect.
    #[error("the catalog service sent a redirect")]
    Redirect,
    /// The status is not a success.
    #[error("the catalog service replied with status {0}")]
    Status(u16),
    /// The reply is over the limit.
    #[error("the catalog is larger than 4 MiB")]
    TooLarge,
    /// The HTTP client cannot start.
    #[error("the HTTP client cannot start")]
    Client,
}

fn transport(error: reqwest::Error) -> FetchError {
    if error.is_timeout() {
        FetchError::Timeout
    } else {
        FetchError::Unreachable
    }
}

/// Gets the catalog at `url`.
pub async fn fetch(url: &str, timeout: Duration) -> Result<Reply, FetchError> {
    let mut builder = client_builder().timeout(timeout);
    // A system proxy cannot reach a server on this machine.
    if url.starts_with("http://127.0.0.1:") {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|_| FetchError::Client)?;
    // The signature is for the body without a compression.
    let response = client
        .get(url)
        .header(header::ACCEPT, "application/json")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::USER_AGENT, "beaver")
        .send()
        .await
        .map_err(transport)?;
    let status = response.status();
    if status.is_redirection() {
        return Err(FetchError::Redirect);
    }
    if !status.is_success() {
        return Err(FetchError::Status(status.as_u16()));
    }
    let mut values = response.headers().get_all(SIGNATURE_HEADER).iter();
    let signature = match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().ok().map(str::to_owned),
        _ => None,
    };
    let body = limited(response).await?;
    Ok(Reply { body, signature })
}

/// The body of the reply, if it is inside the limit.
async fn limited(mut response: Response) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
