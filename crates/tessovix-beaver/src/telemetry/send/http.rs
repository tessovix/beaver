//! The real transport of the usage report.

use std::time::Duration;

use super::{Request, Transport};

/// The limit for the whole request.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(10);
/// The limit to open the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Sends the report with `reqwest`: TLS check on, no redirect, no stored state.
#[derive(Debug, Default, Clone, Copy)]
pub struct HttpTransport;

fn error_kind(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else if error.is_connect() {
        "connect"
    } else if error.is_builder() {
        "builder"
    } else if error.is_request() {
        "request"
    } else {
        "other"
    }
}

impl Transport for HttpTransport {
    async fn post(&self, request: &Request<'_>) -> Result<u16, &'static str> {
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TOTAL_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| error_kind(&error))?;
        let mut builder = client.post(request.url).body(request.body.to_owned());
        for (name, value) in &request.headers {
            builder = builder.header(*name, value);
        }
        let response = builder.send().await.map_err(|error| error_kind(&error))?;
        Ok(response.status().as_u16())
    }
}
