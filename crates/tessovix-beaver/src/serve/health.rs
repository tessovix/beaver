//! The health check of a proxy on this machine.

use std::time::Duration;

use crate::providers::Upstream;

/// Path of the health route of the proxy.
pub(super) const HEALTH_PATH: &str = "/_beaver/health";
const REPLY: &[u8] = b"ok";
const TIMEOUT: Duration = Duration::from_secs(2);
/// The time limit of the probe of an address before a saved key goes there.
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);

#[cfg(test)]
mod tests;

/// True if a Beaver proxy answers on `127.0.0.1:port` in a short time.
pub async fn healthy(port: u16) -> bool {
    check(port).await.unwrap_or(false)
}

/// True if a Beaver proxy answers at `host_and_port` (for example `localhost:4100` or
/// `[::1]:4100`) within 1 second. It sends no key. A failure gives false.
pub async fn is_beaver_at(host_and_port: &str) -> bool {
    let url = format!("http://{host_and_port}{HEALTH_PATH}");
    fetch(&url, PROBE_TIMEOUT).await.unwrap_or(false)
}

/// True if `upstream` is on this machine and a Beaver proxy answers there, on any port. A saved
/// key must never go to such a proxy: it would send the key to its own default provider. A
/// local model server does not answer like Beaver, so it stays usable. If the probe fails, the
/// answer is no.
pub async fn is_local_beaver(upstream: &Upstream) -> bool {
    match upstream.local_host_and_port() {
        Some(address) => is_beaver_at(&address).await,
        None => false,
    }
}

async fn check(port: u16) -> reqwest::Result<bool> {
    fetch(&format!("http://127.0.0.1:{port}{HEALTH_PATH}"), TIMEOUT).await
}

async fn fetch(url: &str, timeout: Duration) -> reqwest::Result<bool> {
    // The check stays on the machine: no HTTP proxy of the environment and no redirect.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .build()?;
    let mut response = client.get(url).send().await?;
    if !response.status().is_success() {
        return Ok(false);
    }
    // An unknown server can send a large reply. Read only what the check needs.
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > REPLY.len() {
            return Ok(false);
        }
    }
    Ok(body == REPLY)
}
