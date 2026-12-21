//! Shared helpers of the tests of the update. No test uses the network or the key of a release.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::io::{self, Cursor, Read};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::digest::hash_reader;
use super::*;
use crate::catalog::testkit::Signer;

mod check;
mod http;
mod install;
mod manifest;
mod skip;

const ASSET: Asset = Asset {
    binary: "beaver-x86_64-unknown-linux-musl",
    manifest: "update.manifest",
    signature: "update.manifest.sig",
};
/// The version of the running program in the tests.
const LOCAL: Version = (0, 0, 1);
const OLD_BODY: &[u8] = b"\x7fELF old program";
const NEW_BODY: &[u8] = b"\x7fELF new program";

fn sha(bytes: &[u8]) -> String {
    hash_reader(Cursor::new(bytes)).unwrap()
}

/// The text of a manifest.
fn manifest_text(version: &str, name: &str, sha256: &str) -> Vec<u8> {
    format!("beaver-update-manifest-v1\nversion={version}\nname={name}\nsha256={sha256}\n")
        .into_bytes()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// A fake program in the directory.
    fn exe(&self) -> PathBuf {
        let exe = self.0.join("beaver");
        std::fs::write(&exe, OLD_BODY).unwrap();
        exe
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A body that fails after some bytes.
struct Broken(usize);

impl Read for Broken {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.0 == 0 {
            return Err(io::Error::other("connection lost"));
        }
        let count = self.0.min(out.len());
        out[..count].fill(b'a');
        self.0 -= count;
        Ok(count)
    }
}

fn far() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

/// A release that a fresh test key signs.
struct Fake {
    signer: Signer,
    manifest: Vec<u8>,
    signature: String,
    binary: Vec<u8>,
    broken: bool,
}

impl Fake {
    /// A release of version 99.0.0 for `binary`.
    fn new(binary: &[u8]) -> Self {
        Self::with_version("99.0.0", binary)
    }

    fn with_version(version: &str, binary: &[u8]) -> Self {
        let signer = Signer::new();
        let manifest = manifest_text(version, ASSET.binary, &sha(binary));
        Self {
            signature: signer.sign(&manifest),
            manifest,
            signer,
            binary: binary.to_vec(),
            broken: false,
        }
    }

    /// Signs `manifest` with the key of this release.
    fn signed(mut self, manifest: Vec<u8>) -> Self {
        self.signature = self.signer.sign(&manifest);
        self.manifest = manifest;
        self
    }

    fn key(&self) -> Vec<u8> {
        self.signer.public().to_vec()
    }
}

impl Fetch for Fake {
    fn open(&self, name: &str) -> Result<Box<dyn Read + Send>, UpdateError> {
        let bytes = match name {
            "update.manifest" => self.manifest.clone(),
            "update.manifest.sig" => self.signature.clone().into_bytes(),
            _ => {
                assert_eq!(name, ASSET.binary);
                if self.broken {
                    return Ok(Box::new(Broken(100)));
                }
                self.binary.clone()
            }
        };
        Ok(Box::new(Cursor::new(bytes)))
    }
}
