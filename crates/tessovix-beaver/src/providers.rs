//! Saved providers: their addresses, their encrypted keys, the Beaver key, and the selected
//! provider of each API.
//!
//! No error message, log line, or `Debug` output holds a key.

use std::io;

mod address;
mod change;
mod crypto;
mod model;
mod presets;
mod snapshot;
mod store;

pub use address::base_url;
pub use change::Change;
pub use crypto::MasterKey;
pub use model::{
    ApiKind, MessagesAuth, OffCause, OffReason, Provider, ProviderFile, SavedKey, Selected,
};
pub use presets::{PRESETS, Preset};
pub use snapshot::{Candidate, Route, Snapshot, Upstream};
pub use store::{MASTER_KEY_VAR, Store, check_master};

/// Why a provider operation is not possible. No message holds a key or file content.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// The provider file exists, and Beaver cannot read it.
    #[error("cannot read the providers file")]
    Read(#[source] io::Error),
    /// Beaver cannot write the provider file.
    #[error("cannot write the providers file")]
    Write(#[source] io::Error),
    /// The provider file is larger than its limit.
    #[error("the providers file is larger than 256 KiB")]
    TooLarge,
    /// The provider file is not the correct JSON.
    #[error("the providers file is not valid: see line {line}, column {column}")]
    Parse {
        /// Line of the problem.
        line: usize,
        /// Column of the problem.
        column: usize,
    },
    /// A value in the provider file breaks a rule.
    #[error("the providers file is not valid: {0}")]
    Invalid(&'static str),
    /// The variable of the master key has a wrong value.
    #[error("BEAVER_MASTER_KEY must be 64 hexadecimal characters")]
    MasterVariable,
    /// Saved keys exist, and there is no master key.
    #[error(
        "the master key is missing, so Beaver cannot use the saved keys. Restore master.key or \
         BEAVER_MASTER_KEY, or remove the saved keys"
    )]
    MasterMissing,
    /// The master key opens no saved key.
    #[error(
        "the master key does not open the saved keys. Restore the correct master key, or remove \
         the saved keys"
    )]
    MasterWrong,
    /// The master key file does not hold 32 bytes.
    #[error("the file master.key is not valid: it must hold 32 bytes")]
    MasterFile,
    /// Beaver cannot read or write the master key file.
    #[error("cannot read or write the file master.key")]
    MasterIo(#[source] io::Error),
    /// A name is empty, too long, or has a control character.
    #[error("a name must have 1 to 64 characters, and no control character")]
    Name,
    /// The key text has a wrong length or a wrong character.
    #[error("a key must have 1 to 512 visible ASCII characters, with no space")]
    KeyText,
    /// The key is a subscription sign-in or a Beaver key.
    #[error("Beaver does not save a Claude subscription sign-in or a Beaver key")]
    KeyRefused,
    /// The base address breaks a rule.
    #[error(
        "the base address must start with https://, or with http:// for 127.0.0.1, [::1], or \
         localhost. It has no user name, query, or fragment"
    )]
    Address,
    /// There are too many providers.
    #[error("Beaver saves 32 providers at the most")]
    ProviderLimit,
    /// A provider has too many keys.
    #[error("Beaver saves 32 keys for each provider at the most")]
    KeyLimit,
    /// No provider or key has the id.
    #[error("the provider or the key does not exist")]
    NotFound,
    /// The cipher or the random source failed.
    #[error("the encryption failed")]
    Crypto,
}

/// Lowercase hexadecimal text of `bytes`.
fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digit = |n: u8| char::from(DIGITS[usize::from(n)]);
    bytes
        .iter()
        .flat_map(|b| [digit(b >> 4), digit(b & 0x0f)])
        .collect()
}

/// The bytes of hexadecimal text. `None` if the text is not pairs of hexadecimal digits.
fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16);
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|[high, low]| u8::try_from(digit(*high)? * 16 + digit(*low)?).ok())
        .collect()
}
