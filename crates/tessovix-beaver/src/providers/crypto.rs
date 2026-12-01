//! The master key, the cipher of a saved key (AES-256-GCM), and the Beaver key.

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::{constant_time, rand};
use sha2::{Digest as _, Sha256};

use super::{ProviderError, from_hex, to_hex};

#[cfg(test)]
mod tests;

/// Start of each Beaver key.
pub(crate) const BEAVER_PREFIX: &str = "beaver-";
const SECRET_BYTES: usize = 32;
/// Separates the associated data of a saved key from other uses of the master key.
const DOMAIN: &str = "beaver-provider-key-v1";

/// The key that encrypts the saved keys. It has no `Debug`, so that it cannot go to a log.
#[derive(Clone, PartialEq, Eq)]
pub struct MasterKey([u8; SECRET_BYTES]);

impl MasterKey {
    /// A new random key.
    pub(super) fn generate() -> Result<Self, ProviderError> {
        random().map(Self)
    }

    /// The key of exactly 32 bytes.
    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }

    /// The key of 64 hexadecimal characters.
    pub(super) fn from_hex(text: &str) -> Option<Self> {
        Self::from_bytes(&from_hex(text)?)
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }

    fn cipher(&self) -> Result<RandomizedNonceKey, ProviderError> {
        RandomizedNonceKey::new(&AES_256_GCM, &self.0).map_err(|_| ProviderError::Crypto)
    }
}

/// What a saved key belongs to. A change of one value stops the decryption.
#[derive(Clone, Copy)]
pub(super) struct Binding<'a> {
    pub(super) provider: &'a str,
    pub(super) key: &'a str,
    pub(super) base_url: &'a str,
}

impl Binding<'_> {
    /// Each value has its length first, so that two bindings cannot give the same bytes.
    fn data(self) -> Vec<u8> {
        let mut data = DOMAIN.as_bytes().to_vec();
        for part in [self.provider, self.key, self.base_url] {
            data.extend_from_slice(&(part.len() as u64).to_be_bytes());
            data.extend_from_slice(part.as_bytes());
        }
        data
    }
}

fn random() -> Result<[u8; SECRET_BYTES], ProviderError> {
    let mut bytes = [0; SECRET_BYTES];
    rand::fill(&mut bytes).map_err(|_| ProviderError::Crypto)?;
    Ok(bytes)
}

/// Encrypts `text` with a new random nonce. Returns the nonce and the ciphertext as hexadecimal
/// text.
pub(super) fn seal(
    master: &MasterKey,
    binding: Binding,
    text: &str,
) -> Result<(String, String), ProviderError> {
    let mut data = text.as_bytes().to_vec();
    let nonce = master
        .cipher()?
        .seal_in_place_append_tag(Aad::from(binding.data()), &mut data)
        .map_err(|_| ProviderError::Crypto)?;
    Ok((to_hex(nonce.as_ref()), to_hex(&data)))
}

/// The text of a saved key. `None` if the master key, the binding, or the data is not correct.
pub(super) fn open(
    master: &MasterKey,
    binding: Binding,
    nonce: &str,
    ciphertext: &str,
) -> Option<String> {
    let nonce: [u8; NONCE_LEN] = from_hex(nonce)?.try_into().ok()?;
    let mut data = from_hex(ciphertext)?;
    let plain = master
        .cipher()
        .ok()?
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(binding.data()),
            &mut data,
        )
        .ok()?;
    String::from_utf8(plain.to_vec()).ok()
}

/// A new Beaver key, and the hash that Beaver saves.
pub(super) fn new_beaver_key() -> Result<(String, String), ProviderError> {
    let key = format!("{BEAVER_PREFIX}{}", to_hex(&random()?));
    let hash = to_hex(&Sha256::digest(key.as_bytes()));
    Ok((key, hash))
}

/// True if `given` has the saved hash. The comparison takes constant time.
pub(super) fn matches_hash(saved: &[u8], given: &[u8]) -> bool {
    constant_time::verify_slices_are_equal(saved, &Sha256::digest(given)).is_ok()
}
