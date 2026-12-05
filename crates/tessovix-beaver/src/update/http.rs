//! The download over HTTP.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use reqwest::{Client, Response, Url};
use tokio::runtime::Handle;

use super::UpdateError;
use super::install::Fetch;

/// The download base URL of the newest release.
pub const DEFAULT_BASE: &str = "https://beaver.tessovix.com/dl/beaver/latest";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The time for a whole update, from the first request to the last byte.
pub(super) const TOTAL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_REDIRECTS: usize = 5;
/// No query and no cookie: the request has no identifier.
const USER_AGENT: &str = "beaver-updater";

/// Checks a base URL that replaces the default: http on the local machine only. A download from
/// another host could give an old or a hostile program.
fn checked_base(text: &str) -> Result<String, UpdateError> {
    let url = Url::parse(text).map_err(|_| UpdateError::BadBase)?;
    let is_local =
        url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost"));
    let is_plain = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if !is_local || !is_plain {
        return Err(UpdateError::BadBase);
    }
    Ok(text.trim_end_matches('/').to_owned())
}

/// The base URL: `replacement` (the value of `TVX_DL_BASE`) if it is not empty, else the default.
pub(super) fn base_url(replacement: Option<&str>) -> Result<String, UpdateError> {
    match replacement.filter(|text| !text.is_empty()) {
        Some(text) => checked_base(text),
        None => Ok(DEFAULT_BASE.to_owned()),
    }
}

/// The download of the release files over HTTP. Its methods block: call them from a blocking
/// thread of the Tokio runtime.
pub struct HttpFetch {
    client: Client,
    base: String,
    handle: Handle,
    deadline: Instant,
}

impl HttpFetch {
    /// A client for `base`, or for the default base if `base` is `None` or empty. A redirect
    /// goes only to https.
    pub fn new(base: Option<&str>, handle: Handle, deadline: Instant) -> Result<Self, UpdateError> {
        let policy = Policy::custom(|attempt| {
            if attempt.url().scheme() == "https" && attempt.previous().len() < MAX_REDIRECTS {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let client = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TOTAL_TIMEOUT)
            .redirect(policy)
            .user_agent(USER_AGENT)
            .build()
            .map_err(UpdateError::Client)?;
        let base = base_url(base)?;
        if base != DEFAULT_BASE {
            eprintln!("Warning: Beaver downloads the update from {base} (TVX_DL_BASE).");
        }
        Ok(Self {
            client,
            base,
            handle,
            deadline,
        })
    }
}

impl Fetch for HttpFetch {
    fn open(&self, name: &str) -> Result<Box<dyn Read + Send>, UpdateError> {
        let download = |source: io::Error| UpdateError::Download {
            name: name.to_owned(),
            source,
        };
        let url = format!("{}/{name}", self.base);
        let response = self
            .handle
            .block_on(
                self.client
                    .get(url)
                    .timeout(remaining(self.deadline))
                    .send(),
            )
            .map_err(|error| download(io::Error::other(error)))?;
        if !response.status().is_success() {
            let status = response.status();
            return Err(download(io::Error::other(format!("status {status}"))));
        }
        Ok(Box::new(Body {
            response,
            handle: self.handle.clone(),
            deadline: self.deadline,
            chunk: Vec::new(),
            position: 0,
        }))
    }
}

/// The body of a response as a blocking reader.
struct Body {
    response: Response,
    handle: Handle,
    deadline: Instant,
    chunk: Vec<u8>,
    position: usize,
}

impl Read for Body {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.position >= self.chunk.len() {
            if Instant::now() >= self.deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match self.handle.block_on(self.response.chunk()) {
                Ok(Some(next)) => {
                    self.chunk = next.to_vec();
                    self.position = 0;
                }
                Ok(None) => return Ok(0),
                Err(error) => return Err(io::Error::other(error)),
            }
        }
        let count = out.len().min(self.chunk.len() - self.position);
        out[..count].copy_from_slice(&self.chunk[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

/// The time that is left until `deadline`.
fn remaining(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}
