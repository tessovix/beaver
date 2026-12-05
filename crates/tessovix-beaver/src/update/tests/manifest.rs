//! The tests of the signed manifest and of the rules that follow it.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::time::{Duration, Instant};

use super::*;
use crate::update::key::{UPDATE_PUBLIC_KEY_HEX, decode_hex};

fn far() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

fn hash() -> String {
    sha(NEW_BODY)
}

fn verify(manifest: &[u8], signature: &str, signer: &Signer) -> Result<Manifest, UpdateError> {
    verify_manifest(manifest, signature, &signer.public(), ASSET.binary)
}

/// The result of a manifest text that the key signs.
fn signed(manifest: &[u8]) -> Result<Manifest, UpdateError> {
    let signer = Signer::new();
    verify(manifest, &signer.sign(manifest), &signer)
}

#[test]
fn the_pinned_key_has_32_bytes() {
    assert_eq!(decode_hex(UPDATE_PUBLIC_KEY_HEX).unwrap().len(), 32);
    assert_eq!(decode_hex("0aFf"), Some(vec![10, 255]));
    assert_eq!(decode_hex("abc"), None);
    assert_eq!(decode_hex("zz"), None);
}

#[test]
fn the_override_of_the_key_needs_a_local_base_and_a_debug_build() {
    let other = "ab".repeat(32);
    let pinned = decode_hex(UPDATE_PUBLIC_KEY_HEX).unwrap();
    assert_eq!(trusted_key(None, Some(&other)).unwrap(), pinned);
    assert_eq!(trusted_key(Some(""), Some(&other)).unwrap(), pinned);
    assert_eq!(
        trusted_key(Some("http://127.0.0.1:1"), None).unwrap(),
        pinned
    );
    let used = trusted_key(Some("http://127.0.0.1:1"), Some(&other)).unwrap();
    assert_eq!(used == pinned, !cfg!(debug_assertions));
}

#[test]
fn a_good_manifest_is_read() {
    let manifest = manifest_text("1.2.3", ASSET.binary, &hash());
    let signer = Signer::new();
    let signature = signer.sign(&manifest);
    let read = verify(&manifest, &signature, &signer).unwrap();
    assert_eq!(read.version, (1, 2, 3));
    assert_eq!(read.sha256, hash());
    // One line feed after the signature is allowed.
    assert!(verify(&manifest, &format!("{signature}\n"), &signer).is_ok());
}

#[test]
fn a_wrong_key_or_a_changed_text_or_signature_is_refused() {
    let manifest = manifest_text("1.2.3", ASSET.binary, &hash());
    let (signer, other) = (Signer::new(), Signer::new());
    let signature = signer.sign(&manifest);
    let bad = |result: Result<Manifest, UpdateError>| {
        assert!(matches!(result, Err(UpdateError::BadSignature)));
    };
    bad(verify(&manifest, &signature, &other));
    let mut changed = manifest.clone();
    changed[30] ^= 1;
    bad(verify(&changed, &signature, &signer));
    let mut raw = base64_decode(&signature);
    raw[0] ^= 1;
    bad(verify(&manifest, &base64_encode(&raw), &signer));
    bad(verify(&manifest, "not base64 !!", &signer));
    bad(verify(&manifest, "", &signer));
    // The signature is checked first: a bad signature over a bad text is a signature error.
    bad(verify(b"junk", &signature, &signer));
}

fn base64_decode(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .unwrap()
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[test]
fn a_file_over_the_limit_is_refused() {
    let signer = Signer::new();
    let manifest = manifest_text("1.2.3", ASSET.binary, &hash());
    let signature = signer.sign(&manifest);
    let long_signature = format!("{signature}{}", "A".repeat(100));
    assert!(matches!(
        verify(&manifest, &long_signature, &signer),
        Err(UpdateError::BadManifest)
    ));
    let mut long = manifest.clone();
    long.extend(std::iter::repeat_n(b'x', 600));
    assert!(matches!(
        verify(&long, &signer.sign(&long), &signer),
        Err(UpdateError::BadManifest)
    ));
}

#[test]
fn a_manifest_with_the_wrong_form_is_refused() {
    let sha = hash();
    let good = |version: &str, name: &str, sha256: &str| manifest_text(version, name, sha256);
    let text = |lines: &[&str]| -> Vec<u8> {
        let mut text = lines.join("\n");
        text.push('\n');
        text.into_bytes()
    };
    let (v, n, s) = (
        "version=1.2.3".to_owned(),
        format!("name={}", ASSET.binary),
        format!("sha256={sha}"),
    );
    let h = "beaver-update-manifest-v1";
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("extra line", text(&[h, &v, &n, &s, "extra=1"])),
        ("missing line", text(&[h, &v, &n])),
        ("wrong order", text(&[h, &n, &v, &s])),
        (
            "wrong header",
            text(&["beaver-update-manifest-v2", &v, &n, &s]),
        ),
        ("no header", text(&[&v, &n, &s, ""])),
        ("wrong name", good("1.2.3", "beaver-other", &sha)),
        (
            "upper case sha",
            good("1.2.3", ASSET.binary, &sha.to_uppercase()),
        ),
        ("short sha", good("1.2.3", ASSET.binary, &sha[..63])),
        ("long sha", good("1.2.3", ASSET.binary, &format!("{sha}0"))),
        ("not hex", good("1.2.3", ASSET.binary, &"g".repeat(64))),
        ("bad version", good("1.2", ASSET.binary, &sha)),
        ("version suffix", good("1.2.3-rc1", ASSET.binary, &sha)),
        ("version prefix", good("v1.2.3", ASSET.binary, &sha)),
        ("empty version", good("", ASSET.binary, &sha)),
        (
            "no last line feed",
            format!("{h}\n{v}\n{n}\n{s}").into_bytes(),
        ),
        (
            "two line feeds",
            format!("{h}\n{v}\n{n}\n{s}\n\n").into_bytes(),
        ),
        (
            "carriage return",
            format!("{h}\r\n{v}\r\n{n}\r\n{s}\r\n").into_bytes(),
        ),
        ("not utf-8", vec![0xff, 0xfe, b'\n']),
        ("empty", Vec::new()),
    ];
    for (what, manifest) in cases {
        let result = signed(&manifest);
        let is_bad = matches!(
            result,
            Err(UpdateError::BadManifest | UpdateError::BadVersion)
        );
        assert!(is_bad, "{what}: {result:?}");
    }
}

#[test]
fn a_version_has_three_numbers() {
    for text in [
        "", "1", "1.2", "1.2.3.4", "1.2.x", "1..3", " 1.2.3", "-1.2.3", "+1.2.3",
    ] {
        assert!(
            matches!(parse_version(text), Err(UpdateError::BadVersion)),
            "{text:?}"
        );
    }
    assert!(parse_version("99999999999999999999.0.0").is_err());
    assert_eq!(parse_version("10.20.30").unwrap(), (10, 20, 30));
    assert_eq!(parse_version("0.0.10").unwrap(), (0, 0, 10));
    let own = parse_version(env!("CARGO_PKG_VERSION")).unwrap();
    assert_eq!(local_version().unwrap(), own);
}

#[test]
fn only_a_signed_newer_version_is_installed() {
    let dir = TempDir::new();
    let exe = dir.exe();
    for (remote, installs) in [
        ("0.0.2", true),
        ("0.1.0", true),
        ("1.0.0", true),
        ("0.0.10", true),
        ("0.0.1", false),
        ("0.0.0", false),
    ] {
        let fake = Fake::with_version(remote, NEW_BODY);
        let found = newest(&exe, &fake, ASSET, LOCAL, &fake.key()).unwrap();
        assert_eq!(found.is_some(), installs, "{remote}");
    }
    // A valid signature over a lower version is a rollback: no install, nothing changes.
    let fake = Fake::with_version("0.0.1", NEW_BODY);
    let outcome = update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap();
    assert_eq!(outcome, Outcome::UpToDate);
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[test]
fn a_bad_signature_or_a_bad_manifest_changes_nothing() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let run = |fake: &Fake, key: &[u8]| update(&exe, fake, ASSET, LOCAL, key, far());
    let fake = Fake::new(NEW_BODY);
    let other = Signer::new().public();
    assert!(matches!(run(&fake, &other), Err(UpdateError::BadSignature)));
    let mut changed = Fake::new(NEW_BODY);
    changed.manifest[30] ^= 1;
    assert!(matches!(
        run(&changed, &changed.key()),
        Err(UpdateError::BadSignature)
    ));
    let wrong_name = Fake::new(NEW_BODY).signed(manifest_text("99.0.0", "other", &hash()));
    assert!(matches!(
        run(&wrong_name, &wrong_name.key()),
        Err(UpdateError::BadManifest)
    ));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[test]
fn a_signed_hash_that_the_program_does_not_have_changes_nothing() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let mut fake = Fake::new(NEW_BODY);
    fake.binary = b"\x7fELF another program".to_vec();
    let error = update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap_err();
    assert!(matches!(error, UpdateError::Mismatch));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}
