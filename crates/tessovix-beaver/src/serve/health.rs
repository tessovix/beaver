//! The health check of a proxy on this machine.

use std::time::Duration;

/// Path of the health route of the proxy.
pub(super) const HEALTH_PATH: &str = "/_beaver/health";
const REPLY: &[u8] = b"ok";
const TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(test)]
mod tests;

/// True if a Beaver proxy answers on `127.0.0.1:port` in a short time.
pub async fn healthy(port: u16) -> bool {
    check(port).await.unwrap_or(false)
}

async fn check(port: u16) -> reqwest::Result<bool> {
    // The check stays on the machine: no HTTP proxy of the environment and no redirect.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TIMEOUT)
        .build()?;
    let url = format!("http://127.0.0.1:{port}{HEALTH_PATH}");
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
