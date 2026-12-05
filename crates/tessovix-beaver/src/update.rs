//! Self-update. Beaver reads a manifest of the newest release and the Ed25519 signature of it.
//! After the signature and the version are good, it downloads the program, checks its SHA-256
//! against the manifest, and replaces itself. The update runs only when the user runs Beaver.

use std::io;

use std::time::Instant;

use tokio::runtime::Handle;

use crate::container::Place;

mod check;
mod digest;
mod http;
mod install;
mod key;
mod manifest;
mod skip;
#[cfg(test)]
mod tests;

pub use check::spawn_auto;
pub use digest::{Asset, Version, asset_for, parse_version};
pub use http::{DEFAULT_BASE, HttpFetch};
pub use install::{Fetch, MAX_BINARY_BYTES, Outcome, install, newest, update};
pub use key::{UPDATE_PUBLIC_KEY_HEX, trusted_key};
pub use manifest::{Manifest, verify_manifest};
pub use skip::{Facts, SkipReason, skip_reason};

/// The variable that replaces the download base URL, for tests.
pub const BASE_VAR: &str = "TVX_DL_BASE";
/// The variable that turns the automatic update off.
pub const NO_UPDATE_VAR: &str = "BEAVER_NO_UPDATE";

const UNSUPPORTED: &str = "Beaver updates itself only on Linux x86_64. Run the installer again to \
     update.";

/// Why an update fails. No message holds a secret.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// `TVX_DL_BASE` is not a safe URL.
    #[error("TVX_DL_BASE must be an http URL on 127.0.0.1 or localhost: change or remove it")]
    BadBase,
    /// The HTTP client cannot start.
    #[error("cannot start the HTTP client")]
    Client(#[source] reqwest::Error),
    /// A download fails.
    #[error("cannot download {name}")]
    Download {
        /// The name of the file.
        name: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The signature of the manifest is not valid: Beaver changes nothing.
    #[error("the signature of the release is not valid: nothing changed")]
    BadSignature,
    /// The manifest has the wrong format, or is too large.
    #[error("the manifest of the release is not valid")]
    BadManifest,
    /// A version is not `X.Y.Z`.
    #[error("a version is not valid")]
    BadVersion,
    /// The key for the check cannot be read.
    #[error("the public key for the update is not valid")]
    BadKey,
    /// The download is larger than the limit.
    #[error("the download is larger than the limit of 64 MiB")]
    TooLarge,
    /// The download is not a Linux program.
    #[error("the download is not a Linux program")]
    NotElf,
    /// The SHA-256 of the download is not the digest of the release.
    #[error("the download does not match the signed SHA-256: nothing changed")]
    Mismatch,
    /// Beaver cannot read its own file.
    #[error("cannot read the running program")]
    ReadSelf(#[source] io::Error),
    /// Beaver cannot write the new file.
    #[error("cannot write the new program next to the running program")]
    Write(#[source] io::Error),
    /// Beaver cannot put the new file in place.
    #[error("cannot replace the running program")]
    Replace(#[source] io::Error),
    /// The task of the update stopped.
    #[error("the update stopped with an error")]
    Task,
}

/// `beaver update`: with `check_only`, says if a newer release exists. Else installs it. It
/// returns the message for the user.
pub async fn command(check_only: bool) -> Result<String, UpdateError> {
    let Some(asset) = asset_for(std::env::consts::OS, std::env::consts::ARCH) else {
        return Ok(UNSUPPORTED.to_owned());
    };
    let exe = std::env::current_exe().map_err(UpdateError::ReadSelf)?;
    // A bad container setting counts as a container: fail closed.
    let container = Place::detect().map_or(true, |place| place.is_container());
    let handle = Handle::current();
    tokio::task::spawn_blocking(move || {
        let no_update = std::env::var(NO_UPDATE_VAR).ok();
        let auto = crate::app::auto_update_setting();
        let facts = Facts::probe(no_update.as_deref(), auto, container, &exe);
        let reason = skip_reason(&facts);
        // The user asks for this update. Only a place that Beaver cannot change stops it.
        if let Some(reason) = reason.filter(SkipReason::blocks_command) {
            return Ok(format!("Beaver does not update here: {reason}."));
        }
        let base = std::env::var(BASE_VAR).ok();
        let deadline = Instant::now() + http::TOTAL_TIMEOUT;
        let fetch = HttpFetch::new(base.as_deref(), handle, deadline)?;
        let local = local_version()?;
        let key = key::key_from_env(base.as_deref())?;
        let message = match check_only {
            true => match newest(&exe, &fetch, asset, local, &key)? {
                Some(_) => Outcome::Available,
                None => Outcome::UpToDate,
            },
            false => update(&exe, &fetch, asset, local, &key, deadline)?,
        }
        .message();
        Ok(match reason {
            Some(reason) => format!("{message}\nThe automatic update is off: {reason}."),
            None => message.to_owned(),
        })
    })
    .await
    .map_err(|_| UpdateError::Task)?
}

/// The version of the running program.
pub(crate) fn local_version() -> Result<Version, UpdateError> {
    parse_version(env!("CARGO_PKG_VERSION"))
}
