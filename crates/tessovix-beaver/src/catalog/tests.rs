#![allow(clippy::unwrap_used, reason = "test code")]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::{PINNED_KEY, Source, URL};

/// The public key as the service publishes it: the body of a PEM `SubjectPublicKeyInfo`.
const PUBLISHED: &str = "MCowBQYDK2VwAyEAq9yv4+3EeyMHKsfVYBhkcz1lYgIXSUeHNnN6tNgYX3k=";

#[test]
fn the_pinned_key_is_the_published_key() {
    let der = STANDARD.decode(PUBLISHED).unwrap();
    assert_eq!(der.len(), 44);
    assert_eq!(der[12..], PINNED_KEY);
}

#[test]
fn the_normal_source_uses_the_pinned_key_and_https() {
    let source = Source::pinned();
    assert_eq!((source.url.as_str(), source.key), (URL, PINNED_KEY));
    assert!(URL.starts_with("https://api.freellmapi.co/"));
}
