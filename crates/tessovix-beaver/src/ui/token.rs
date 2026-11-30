//! The token of one run. A page needs it to read or change the setup.

use sha2::{Digest as _, Sha256};
use uuid::Uuid;

/// A random secret. It has no `Debug`, so that it cannot go to a log by accident.
pub(super) struct Token(String);

impl Token {
    /// Two random UUID v4 values in the simple form.
    pub(super) fn new() -> Self {
        let (a, b) = (Uuid::new_v4().simple(), Uuid::new_v4().simple());
        Self(format!("{a}{b}"))
    }

    /// The secret, for the address that the user opens.
    pub(super) fn reveal(&self) -> &str {
        &self.0
    }

    /// Compares the hashes in constant time.
    pub(super) fn matches(&self, given: &[u8]) -> bool {
        let ours = Sha256::digest(self.0.as_bytes());
        let theirs = Sha256::digest(given);
        let difference = ours
            .iter()
            .zip(theirs.iter())
            .fold(0u8, |sum, (a, b)| sum | (a ^ b));
        std::hint::black_box(difference) == 0
    }
}
