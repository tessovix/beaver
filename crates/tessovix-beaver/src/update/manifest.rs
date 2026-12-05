//! The signed manifest of a release. Pure: no I/O. Beaver checks the signature first, then
//! reads the text.

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::UpdateError;
use super::digest::{Version, parse_version};

/// The largest manifest that Beaver reads.
pub(super) const MAX_MANIFEST_BYTES: u64 = 512;
/// The largest signature file that Beaver reads.
pub(super) const MAX_SIGNATURE_BYTES: u64 = 128;
const HEADER: &str = "beaver-update-manifest-v1";
const HEX_CHARS: usize = 64;

/// What the manifest says about the release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The version of the release.
    pub version: Version,
    /// The SHA-256 of the program, in lower case hex.
    pub sha256: String,
}

/// Checks the Ed25519 `signature` (standard base64) of `manifest` with `key`, then reads the
/// manifest: the header, `version=X.Y.Z`, `name=<binary>` and `sha256=<64 lower case hex>`,
/// each line ended by a line feed. Any other text is an error.
pub fn verify_manifest(
    manifest: &[u8],
    signature: &str,
    key: &[u8],
    binary: &str,
) -> Result<Manifest, UpdateError> {
    if manifest.len() as u64 > MAX_MANIFEST_BYTES || signature.len() as u64 > MAX_SIGNATURE_BYTES {
        return Err(UpdateError::BadManifest);
    }
    let signature = signature.strip_suffix('\n').unwrap_or(signature);
    let signature = STANDARD
        .decode(signature)
        .map_err(|_| UpdateError::BadSignature)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(manifest, &signature)
        .map_err(|_| UpdateError::BadSignature)?;
    parse_manifest(manifest, binary)
}

fn parse_manifest(manifest: &[u8], binary: &str) -> Result<Manifest, UpdateError> {
    let text = std::str::from_utf8(manifest).map_err(|_| UpdateError::BadManifest)?;
    let body = text.strip_suffix('\n').ok_or(UpdateError::BadManifest)?;
    let lines: Vec<&str> = body.split('\n').collect();
    let [header, version, name, sha256] = lines[..] else {
        return Err(UpdateError::BadManifest);
    };
    let version = version
        .strip_prefix("version=")
        .ok_or(UpdateError::BadManifest)?;
    let sha256 = sha256
        .strip_prefix("sha256=")
        .ok_or(UpdateError::BadManifest)?;
    let is_hex = sha256.len() == HEX_CHARS
        && sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if header != HEADER || name.strip_prefix("name=") != Some(binary) || !is_hex {
        return Err(UpdateError::BadManifest);
    }
    Ok(Manifest {
        version: parse_version(version)?,
        sha256: sha256.to_owned(),
    })
}
