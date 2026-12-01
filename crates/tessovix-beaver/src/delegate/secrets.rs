//! Finds secret content in a text that would go to a provider. Pure: no I/O.

use std::fmt;

#[cfg(test)]
mod tests;

const PRIVATE_MARKERS: [&str; 2] = ["-----BEGIN", "---- BEGIN"];
/// The words of a private key marker are in this number of characters.
const MARKER_CHARS: usize = 80;
/// A token with one of these starts has letters, digits, `_`, and `-`.
const PREFIXES: [&str; 14] = [
    "sk-",
    "sk_live_",
    "rk_live_",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xai-",
    "AIza",
];
/// This prefix is also the end of English words, such as "task-".
const WORD_PREFIX: &str = "sk-";
/// These starts are also parts of names in code, such as `npm_config_registry`. A token starts a
/// word, and has only letters and digits.
const PLAIN_PREFIXES: [&str; 3] = ["gsk_", "hf_", "npm_"];
const TOKEN_CHARS: usize = 16;
const AWS_PREFIXES: [&str; 2] = ["AKIA", "ASIA"];
const BEAVER_PREFIX: &[u8] = b"beaver-";
const BEAVER_CHARS: usize = 64;
/// A search for a shorter saved key finds normal words.
pub(super) const MIN_SAVED_BYTES: usize = 8;

/// The kind of a secret. Its text never holds the secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    /// A private key block.
    PrivateKey,
    /// A token with a known start.
    Token,
    /// A key that Beaver saved.
    SavedKey,
}

impl fmt::Display for SecretKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PrivateKey => "a private key block",
            Self::Token => "a token with a known prefix",
            Self::SavedKey => "a saved provider key",
        })
    }
}

/// The first kind of secret in `text`. `saved` are the saved provider keys.
pub(super) fn find(text: &str, saved: &[String]) -> Option<SecretKind> {
    let is_saved = |key: &String| key.len() >= MIN_SAVED_BYTES && text.contains(key.as_str());
    if saved.iter().any(is_saved) {
        Some(SecretKind::SavedKey)
    } else if has_private_key(text) {
        Some(SecretKind::PrivateKey)
    } else if has_token(text) {
        Some(SecretKind::Token)
    } else {
        None
    }
}

fn has_private_key(text: &str) -> bool {
    PRIVATE_MARKERS.iter().any(|marker| {
        text.match_indices(marker).any(|(at, _)| {
            let line = text[at..].lines().next().unwrap_or_default();
            let start: String = line.chars().take(MARKER_CHARS).collect();
            start.contains("PRIVATE KEY")
        })
    })
}

/// True if the text before a token lets a token start here.
fn starts_word(before: &[u8]) -> bool {
    match before {
        // An escape in a string, or in a URL.
        [.., b'\\', b'n' | b'r' | b't'] => true,
        [.., b'%', high, low] if high.is_ascii_hexdigit() && low.is_ascii_hexdigit() => true,
        [.., last] => !last.is_ascii_alphanumeric(),
        [] => true,
    }
}

/// True if `bytes` starts with the characters of a token.
fn is_long(bytes: &[u8], permitted: fn(u8) -> bool) -> bool {
    let run = bytes.iter().take_while(|b| permitted(**b));
    run.take(TOKEN_CHARS).count() == TOKEN_CHARS
}

/// True if a token with one of these starts is in `text`. `at_word`: it must start a word.
fn has_prefixed(
    text: &str,
    prefixes: &[&str],
    permitted: fn(u8) -> bool,
    at_word: fn(&str) -> bool,
) -> bool {
    let bytes = text.as_bytes();
    prefixes.iter().any(|prefix| {
        text.match_indices(prefix).any(|(at, _)| {
            is_long(&bytes[at + prefix.len()..], permitted)
                && (!at_word(prefix) || starts_word(&bytes[..at]))
        })
    })
}

fn has_token(text: &str) -> bool {
    let prefixed = has_prefixed(
        text,
        &PREFIXES,
        |b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'),
        |prefix| prefix == WORD_PREFIX,
    );
    let plain = has_prefixed(
        text,
        &PLAIN_PREFIXES,
        |b| b.is_ascii_alphanumeric(),
        |_| true,
    );
    let aws = has_prefixed(
        text,
        &AWS_PREFIXES,
        |b| b.is_ascii_uppercase() || b.is_ascii_digit(),
        |_| false,
    );
    let beaver = text
        .as_bytes()
        .windows(BEAVER_PREFIX.len() + BEAVER_CHARS)
        .any(|part| {
            let (start, secret) = part.split_at(BEAVER_PREFIX.len());
            start.eq_ignore_ascii_case(BEAVER_PREFIX) && secret.iter().all(u8::is_ascii_hexdigit)
        });
    prefixed || plain || aws || beaver
}
