//! One `GET /v1/models` request with the saved key. It follows the rules of the proxy: no
//! redirect, no system proxy for an `http` loopback address, and never to the proxy itself.

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::{Response, header};

use super::{Model, parse};
use crate::providers::Upstream;
use crate::serve::client_builder;

#[cfg(test)]
mod tests;

/// The longest time of one request, with its reply.
pub const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REPLY_BYTES: usize = 8 * 1024 * 1024;

/// The provider that Beaver asks, with its first enabled key.
#[derive(Debug)]
pub struct Target {
    /// Provider id.
    pub provider: String,
    /// The address and the saved key.
    pub upstream: Upstream,
}

/// Why a try gave no list. No message holds a key, or text of the provider.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// The saved key would go to this proxy, and from there to the default provider.
    #[error("the provider address is this machine at the port of the proxy")]
    OwnAddress,
    /// No connection, or the reply stopped.
    #[error("Beaver cannot get a reply from the provider")]
    Unreachable,
    /// The time limit passed.
    #[error("the provider did not reply in time")]
    Timeout,
    /// The reply is a redirect.
    #[error("the provider sent a redirect")]
    Redirect,
    /// The status is not a success.
    #[error("the provider replied with status {0}")]
    Status(u16),
    /// The reply is over the limit.
    #[error("the reply is larger than 8 MiB")]
    TooLarge,
    /// The reply is not a list with a model.
    #[error("the reply is not a model list")]
    NotAList,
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

/// Gets the models of `target`. `proxy_ports` are the ports of this proxy.
pub async fn fetch(
    target: &Target,
    proxy_ports: &[u16],
    timeout: Duration,
) -> Result<BTreeMap<String, Model>, FetchError> {
    let upstream = &target.upstream;
    if upstream
        .local_port
        .is_some_and(|port| proxy_ports.contains(&port))
    {
        return Err(FetchError::OwnAddress);
    }
    if crate::serve::is_local_beaver(upstream).await {
        return Err(FetchError::OwnAddress);
    }
    let mut builder = client_builder().timeout(timeout);
    if upstream.direct {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|_| FetchError::Client)?;
    let (name, value) = &upstream.auth;
    let response = client
        .get(format!("{}/v1/models", upstream.base))
        .header(name, value)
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
    let body = limited(response).await?;
    parse::parse(&body).ok_or(FetchError::NotAList)
}

/// The body of the reply, if it is inside the limit.
async fn limited(mut response: Response) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if body.len() + chunk.len() > MAX_REPLY_BYTES {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
