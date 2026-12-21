//! The download over HTTP.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use reqwest::{Client, Response, Url};
use tokio::runtime::Handle;

use super::UpdateError;
use super::install::Fetch;

/// The download base URL of the newest release.
pub const DEFAULT_BASE: &str = "https://beaver.tessovix.com/dl/beaver/latest";
/// The GitHub download base. The site redirects each file name to it, so the file names match.
/// It is a fixed constant: it never comes from user input or from the environment.
///
/// The host is not trusted. `install` checks the Ed25519 signature of `update.manifest` and the
/// SHA-256 digests of the files after the download, for each host.
pub const FALLBACK_BASE: &str = "https://github.com/tessovix/beaver/releases/latest/download";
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
    /// The second base. It is set only for the default base.
    fallback: Option<String>,
    /// True after the notice about the fallback was printed.
    has_notified: AtomicBool,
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
        let fallback = (base == DEFAULT_BASE).then(|| FALLBACK_BASE.to_owned());
        Ok(Self {
            client,
            base,
            fallback,
            has_notified: AtomicBool::new(false),
            handle,
            deadline,
        })
    }

    /// Test only: replaces the fallback base, which can be a loopback http base.
    #[cfg(test)]
    pub(super) fn with_fallback(mut self, base: String) -> Self {
        self.fallback = Some(base);
        self
    }

    /// Test only: true if the notice about the fallback was printed.
    #[cfg(test)]
    pub(super) fn has_notified(&self) -> bool {
        self.has_notified.load(Ordering::SeqCst)
    }

    /// Sends the request for `name` to `base`.
    fn send(&self, base: &str, name: &str) -> Result<Response, reqwest::Error> {
        // The async block builds the request inside the runtime: its timer needs the context.
        self.handle.block_on(async {
            self.client
                .get(format!("{base}/{name}"))
                .timeout(remaining(self.deadline))
                .send()
                .await
        })
    }
}

impl Fetch for HttpFetch {
    fn open(&self, name: &str) -> Result<Box<dyn Read + Send>, UpdateError> {
        let download = |source: io::Error| UpdateError::Download {
            name: name.to_owned(),
            source,
        };
        let response = match self.send(&self.base, name) {
            Ok(response) => response,
            Err(first) => {
                let Some(fallback) = &self.fallback else {
                    return Err(download(io::Error::other(first)));
                };
                if !self.has_notified.swap(true, Ordering::SeqCst) {
                    eprintln!("Beaver: cannot reach beaver.tessovix.com. Trying GitHub.");
                }
                self.send(fallback, name).map_err(|second| {
                    download(io::Error::other(format!(
                        "beaver.tessovix.com: {first}; github.com: {second}"
                    )))
                })?
            }
        };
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
