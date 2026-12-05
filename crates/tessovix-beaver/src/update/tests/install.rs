//! The tests of the install.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::time::SystemTime;

use super::*;
use crate::update::install::remove_stale_temps;

#[test]
fn the_same_digest_means_up_to_date() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let fake = Fake::new(OLD_BODY);
    assert_eq!(
        update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap(),
        Outcome::UpToDate
    );
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[test]
fn a_new_release_is_installed_and_the_old_program_is_kept() {
    let dir = TempDir::new();
    let exe = dir.exe();
    // An older `.old` is replaced.
    std::fs::write(dir.0.join("beaver.old"), b"older").unwrap();
    let fake = Fake::new(NEW_BODY);
    assert!(
        newest(&exe, &fake, ASSET, LOCAL, &fake.key())
            .unwrap()
            .is_some()
    );
    assert_eq!(
        update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap(),
        Outcome::Updated
    );
    assert_eq!(std::fs::read(&exe).unwrap(), NEW_BODY);
    assert_eq!(std::fs::read(dir.0.join("beaver.old")).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver", "beaver.old"]);
    assert_eq!(
        update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap(),
        Outcome::UpToDate
    );
}

#[test]
fn a_digest_mismatch_keeps_the_program() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let mut fake = Fake::new(NEW_BODY);
    fake.binary = b"\x7fELF tampered".to_vec();
    let error = update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap_err();
    assert!(matches!(error, UpdateError::Mismatch));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[test]
fn a_body_over_the_limit_is_refused() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let fake = Fake::new(NEW_BODY);
    let digest = sha(NEW_BODY);
    let limit = NEW_BODY.len() as u64;
    // Exactly at the limit is good.
    install(&exe, &fake, ASSET, &digest, limit, far()).unwrap();
    let dir = TempDir::new();
    let exe = dir.exe();
    let error = install(&exe, &fake, ASSET, &digest, limit - 1, far()).unwrap_err();
    assert!(matches!(error, UpdateError::TooLarge));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[test]
fn a_body_without_the_elf_magic_is_refused() {
    for body in [&b"#!/bin/sh\necho hi\n"[..], b"", b"\x7fEL"] {
        let dir = TempDir::new();
        let exe = dir.exe();
        let fake = Fake::new(body);
        let error = update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap_err();
        assert!(matches!(error, UpdateError::NotElf), "{body:?}");
        assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
        assert_eq!(dir.names(), ["beaver"]);
    }
}

#[test]
fn a_failure_after_the_temporary_file_exists_removes_it() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let mut fake = Fake::new(NEW_BODY);
    fake.broken = true;
    let error = update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).unwrap_err();
    assert!(matches!(error, UpdateError::Download { .. }));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[test]
fn a_deadline_in_the_past_stops_the_install() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let fake = Fake::new(NEW_BODY);
    let digest = sha(NEW_BODY);
    let error = install(
        &exe,
        &fake,
        ASSET,
        &digest,
        MAX_BINARY_BYTES,
        Instant::now(),
    )
    .unwrap_err();
    assert!(matches!(error, UpdateError::Download { .. }));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[cfg(unix)]
#[cfg(unix)]
#[test]
fn the_new_program_gets_the_mode_of_the_old_program() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    let dir = TempDir::new();
    let exe = dir.exe();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    {
        let fake = Fake::new(NEW_BODY);
        update(&exe, &fake, ASSET, LOCAL, &fake.key(), far())
    }
    .unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&exe), 0o700);
}

#[test]
fn an_older_backup_stays_until_the_new_one_is_ready() {
    let dir = TempDir::new();
    let exe = dir.exe();
    std::fs::write(dir.0.join("beaver.old"), b"older").unwrap();
    let mut fake = Fake::new(NEW_BODY);
    fake.binary = b"\x7fELF tampered".to_vec();
    assert!(update(&exe, &fake, ASSET, LOCAL, &fake.key(), far()).is_err());
    assert_eq!(std::fs::read(dir.0.join("beaver.old")).unwrap(), b"older");
}

#[test]
fn old_temporary_files_are_removed_and_links_are_not_followed() {
    let dir = TempDir::new();
    let path = |name: &str| dir.0.join(name);
    let now = SystemTime::now();
    let age = |name: &str, hours: u64| {
        let file = std::fs::File::options()
            .write(true)
            .open(path(name))
            .unwrap();
        file.set_modified(now - Duration::from_secs(hours * 3600))
            .unwrap();
    };
    for name in [
        ".beaver-update-old.tmp",
        ".beaver-update-new.tmp",
        "other.tmp",
        "keep",
    ] {
        std::fs::write(path(name), "x").unwrap();
    }
    age(".beaver-update-old.tmp", 2);
    age("other.tmp", 2);
    age("keep", 2);
    // A link with the name of a temporary file: Beaver removes neither the link nor its target.
    #[cfg(unix)]
    std::os::unix::fs::symlink(path("keep"), path(".beaver-update-link.tmp")).unwrap();
    remove_stale_temps(&dir.0, now);
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut want = vec![".beaver-update-new.tmp", "keep", "other.tmp"];
    #[cfg(unix)]
    want.insert(0, ".beaver-update-link.tmp");
    assert_eq!(dir.names(), want);
}
