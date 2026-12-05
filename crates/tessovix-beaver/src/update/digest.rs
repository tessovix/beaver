//! The digest file of a release, the asset names, and the hash of a stream.

use std::io::{self, Read};

use sha2::{Digest, Sha256};

use super::UpdateError;

/// The largest digest file that Beaver reads.
pub(super) const MAX_DIGEST_BYTES: u64 = 1024;
/// The largest version file that Beaver reads.
pub(super) const MAX_VERSION_BYTES: u64 = 32;
const HEX_CHARS: usize = 64;
const CHUNK_BYTES: usize = 64 * 1024;

/// The files of a release for one system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// The name of the raw program.
    pub binary: &'static str,
    /// The name of the file with the SHA-256 of the program.
    pub digest: &'static str,
    /// The name of the file with the version of the release.
    pub version: &'static str,
}

/// The release files for the operating system `os` and the processor `arch`, as the names of
/// `std::env::consts`. `None` if Beaver cannot update itself on that system.
pub fn asset_for(os: &str, arch: &str) -> Option<Asset> {
    match (os, arch) {
        ("linux", "x86_64") => Some(Asset {
            binary: "beaver-x86_64-unknown-linux-musl",
            digest: "beaver-x86_64-unknown-linux-musl.sha256",
            version: "version.txt",
        }),
        _ => None,
    }
}

/// Reads the digest file `<hex>  <name>`. The name must be `binary`. Returns the hex in lower
/// case.
pub fn parse_digest(text: &str, binary: &str) -> Result<String, UpdateError> {
    if text.len() as u64 > MAX_DIGEST_BYTES {
        return Err(UpdateError::BadDigest);
    }
    let line = text.strip_suffix('\n').unwrap_or(text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let (hex, name) = line.split_once("  ").ok_or(UpdateError::BadDigest)?;
    let is_hex = hex.len() == HEX_CHARS && hex.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_hex || name != binary {
        return Err(UpdateError::BadDigest);
    }
    Ok(hex.to_ascii_lowercase())
}

/// A release version: major, minor, patch. The tuple order is the version order.
pub type Version = (u64, u64, u64);

/// Reads `X.Y.Z`: three numbers with dots, an optional line end, and no other text.
pub fn parse_version(text: &str) -> Result<Version, UpdateError> {
    if text.len() as u64 > MAX_VERSION_BYTES {
        return Err(UpdateError::BadVersion);
    }
    let line = text.strip_suffix('\n').unwrap_or(text);
    let mut parts = line.split('.').map(|part| {
        let is_number = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        part.parse::<u64>().ok().filter(|_| is_number)
    });
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Some(major)), Some(Some(minor)), Some(Some(patch)), None) => {
            Ok((major, minor, patch))
        }
        _ => Err(UpdateError::BadVersion),
    }
}

/// A SHA-256 that grows with the bytes that Beaver gives it.
#[derive(Default)]
pub(super) struct Hasher(Sha256);

impl Hasher {
    pub(super) fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// The hash in lower case hex.
    pub(super) fn finish(self) -> String {
        self.0
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// The SHA-256 of a stream. It never holds more than one chunk in memory.
pub(super) fn hash_reader(mut reader: impl Read) -> io::Result<String> {
    let mut hasher = Hasher::default();
    let mut chunk = vec![0_u8; CHUNK_BYTES];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(hasher.finish()),
            Ok(count) => hasher.update(&chunk[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}
