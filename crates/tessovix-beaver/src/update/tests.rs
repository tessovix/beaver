use std::io::{self, Cursor, Read};
use std::path::PathBuf;

use super::check::{check_due, is_due, read_state};
use super::digest::hash_reader;
use super::http::{DEFAULT_BASE, base_url};
use super::install::remove_stale_temps;
#[cfg(unix)]
use super::skip::mode_is_shared;
use super::skip::{developer_build, effective_uid};
use super::*;
use std::time::{Duration, Instant, SystemTime};

const ASSET: Asset = Asset {
    binary: "beaver-x86_64-unknown-linux-musl",
    digest: "beaver-x86_64-unknown-linux-musl.sha256",
    version: "version.txt",
};
/// The version of the running program in the tests.
const LOCAL: Version = (0, 0, 1);
const HOUR: i64 = 3600;
const OLD_BODY: &[u8] = b"\x7fELF old program";
const NEW_BODY: &[u8] = b"\x7fELF new program";

fn sha(bytes: &[u8]) -> String {
    hash_reader(Cursor::new(bytes)).unwrap()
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

struct Fake {
    version: String,
    digest_file: String,
    binary: Vec<u8>,
    broken: bool,
}

impl Fake {
    fn new(binary: &[u8]) -> Self {
        Self {
            version: "99.0.0\n".to_owned(),
            digest_file: format!("{}  {}\n", sha(binary), ASSET.binary),
            binary: binary.to_vec(),
            broken: false,
        }
    }
}

impl Fetch for Fake {
    fn open(&self, name: &str) -> Result<Box<dyn Read + Send>, UpdateError> {
        if name == ASSET.version {
            return Ok(Box::new(Cursor::new(self.version.clone().into_bytes())));
        }
        if name == ASSET.digest {
            return Ok(Box::new(Cursor::new(self.digest_file.clone().into_bytes())));
        }
        assert_eq!(name, ASSET.binary);
        if self.broken {
            return Ok(Box::new(Broken(100)));
        }
        Ok(Box::new(Cursor::new(self.binary.clone())))
    }
}

#[test]
fn a_good_digest_file_gives_the_lower_case_hex() {
    let hex = "AB".repeat(32);
    let text = format!("{hex}  {}\n", ASSET.binary);
    assert_eq!(
        parse_digest(&text, ASSET.binary).unwrap(),
        hex.to_lowercase()
    );
    let crlf = format!("{hex}  {}\r\n", ASSET.binary);
    assert!(parse_digest(&crlf, ASSET.binary).is_ok());
}

#[test]
fn a_bad_digest_file_is_refused() {
    let hex = "a".repeat(64);
    let name = ASSET.binary;
    for text in [
        String::new(),
        format!("{hex} {name}"),
        format!("{hex}  {name}\nsecond line"),
        format!("{}  {name}", "a".repeat(63)),
        format!("{}  {name}", "g".repeat(64)),
        format!("{hex}  other-name"),
        format!("{hex}  {name}.tar.gz"),
        format!("{hex}  {}", "x".repeat(2000)),
    ] {
        assert!(
            matches!(parse_digest(&text, name), Err(UpdateError::BadDigest)),
            "{text:?}"
        );
    }
}

#[test]
fn only_linux_x86_64_has_an_asset() {
    assert_eq!(asset_for("linux", "x86_64"), Some(ASSET));
    assert_eq!(asset_for("linux", "aarch64"), None);
    assert_eq!(asset_for("windows", "x86_64"), None);
    assert_eq!(asset_for("macos", "aarch64"), None);
}

#[test]
fn the_check_is_due_after_24_hours() {
    let now = 1_000_000;
    assert!(is_due(None, now));
    assert!(!is_due(Some(now), now));
    assert!(!is_due(Some(now - 23 * HOUR), now));
    assert!(is_due(Some(now - 24 * HOUR), now));
    assert!(is_due(Some(now - 100 * HOUR), now));
    // The clock went back: the saved time is in the future.
    assert!(is_due(Some(now + HOUR), now));
    // Bad data: a negative time, and times that overflow a subtraction.
    assert!(is_due(Some(i64::MIN), now));
    assert!(is_due(Some(-1), now));
    assert!(is_due(Some(i64::MAX), now));
    assert!(is_due(Some(0), i64::MAX));
    assert!(is_due(Some(now), i64::MAX));
    assert!(!is_due(Some(i64::MAX), i64::MAX));
}

#[test]
fn a_bad_state_file_means_check_now() {
    let dir = TempDir::new();
    let path = dir.0.join("update-check.json");
    assert_eq!(read_state(&path), None);
    for text in ["", "not json", "{\"checked_at\": \"x\"}", "{}"] {
        std::fs::write(&path, text).unwrap();
        assert_eq!(read_state(&path), None, "{text:?}");
    }
    std::fs::write(&path, "x".repeat(5000)).unwrap();
    assert_eq!(read_state(&path), None);
}

#[test]
fn a_due_check_runs_once_and_saves_the_time_first() {
    let dir = TempDir::new();
    let path = dir.0.join("update-check.json");
    let failed = check_due(&path, 5000, || Err(UpdateError::Mismatch));
    assert!(failed.is_err());
    assert_eq!(read_state(&path), Some(5000));
    let skipped = check_due(&path, 5000 + HOUR, || panic!("not due"));
    assert_eq!(skipped.unwrap(), Outcome::UpToDate);
    let again = check_due(&path, 5000 + 24 * HOUR, || Ok(Outcome::Updated));
    assert_eq!(again.unwrap(), Outcome::Updated);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn the_same_digest_means_up_to_date() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let fake = Fake::new(OLD_BODY);
    assert_eq!(
        update(&exe, &fake, ASSET, LOCAL, far()).unwrap(),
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
    assert!(newest(&exe, &fake, ASSET, LOCAL).unwrap().is_some());
    assert_eq!(
        update(&exe, &fake, ASSET, LOCAL, far()).unwrap(),
        Outcome::Updated
    );
    assert_eq!(std::fs::read(&exe).unwrap(), NEW_BODY);
    assert_eq!(std::fs::read(dir.0.join("beaver.old")).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver", "beaver.old"]);
    assert_eq!(
        update(&exe, &fake, ASSET, LOCAL, far()).unwrap(),
        Outcome::UpToDate
    );
}

#[test]
fn a_digest_mismatch_keeps_the_program() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let mut fake = Fake::new(NEW_BODY);
    fake.binary = b"\x7fELF tampered".to_vec();
    let error = update(&exe, &fake, ASSET, LOCAL, far()).unwrap_err();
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
        let error = update(&exe, &fake, ASSET, LOCAL, far()).unwrap_err();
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
    let error = update(&exe, &fake, ASSET, LOCAL, far()).unwrap_err();
    assert!(matches!(error, UpdateError::Download { .. }));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
    assert_eq!(dir.names(), ["beaver"]);
}

#[test]
fn a_bad_digest_file_stops_before_any_write() {
    let dir = TempDir::new();
    let exe = dir.exe();
    let mut fake = Fake::new(NEW_BODY);
    fake.digest_file = format!("{}  wrong-name\n", sha(NEW_BODY));
    assert!(matches!(
        update(&exe, &fake, ASSET, LOCAL, far()),
        Err(UpdateError::BadDigest)
    ));
    assert_eq!(dir.names(), ["beaver"]);
}

fn facts() -> Facts<'static> {
    Facts {
        no_update: None,
        auto_setting: true,
        container: false,
        writable: true,
        shared_directory: false,
        root: false,
        developer_build: false,
    }
}

#[test]
fn the_skip_rules_have_a_reason() {
    assert_eq!(skip_reason(&facts()), None);
    let with = |change: fn(&mut Facts)| {
        let mut f = facts();
        change(&mut f);
        skip_reason(&f)
    };
    assert_eq!(with(|f| f.no_update = Some("")), None);
    assert_eq!(
        with(|f| f.no_update = Some("1")),
        Some(SkipReason::EnvVariable)
    );
    assert_eq!(with(|f| f.auto_setting = false), Some(SkipReason::Setting));
    assert_eq!(with(|f| f.container = true), Some(SkipReason::Container));
    assert_eq!(with(|f| f.writable = false), Some(SkipReason::NotWritable));
    assert_eq!(
        with(|f| f.shared_directory = true),
        Some(SkipReason::SharedDirectory)
    );
    assert_eq!(with(|f| f.root = true), Some(SkipReason::Root));
    assert_eq!(
        with(|f| f.developer_build = true),
        Some(SkipReason::DeveloperBuild)
    );
    assert!(!SkipReason::EnvVariable.blocks_command());
    assert!(!SkipReason::Setting.blocks_command());
    assert!(SkipReason::Container.blocks_command());
    assert!(SkipReason::Root.blocks_command());
}

#[cfg(unix)]
#[test]
fn a_directory_that_each_user_writes_needs_the_sticky_bit() {
    assert!(!mode_is_shared(0o755));
    assert!(!mode_is_shared(0o775));
    assert!(mode_is_shared(0o777));
    assert!(mode_is_shared(0o757));
    assert!(!mode_is_shared(0o1777));
}

#[test]
fn the_effective_user_is_the_second_uid() {
    let status = "Name:\tbeaver\nUid:\t1000\t0\t1000\t1000\nGid:\t1\t1\t1\t1\n";
    assert_eq!(effective_uid(status), Some(0));
    assert_eq!(effective_uid("Uid:\t0\t1000\t0\t0\n"), Some(1000));
    assert_eq!(effective_uid("Name:\tx\n"), None);
    assert_eq!(effective_uid("Uid:\t1000\n"), None);
    assert_eq!(effective_uid("Uid:\tx\ty\n"), None);
}

#[test]
fn only_a_cargo_target_directory_is_a_developer_build() {
    let dir = TempDir::new();
    let target = dir.0.join("project/target");
    std::fs::create_dir_all(target.join("debug")).unwrap();
    let exe = target.join("debug/beaver");
    // No `Cargo.toml` in the parent.
    assert!(!developer_build(&exe));
    std::fs::write(dir.0.join("project/Cargo.toml"), "").unwrap();
    assert!(developer_build(&exe));
    // A `target` directory without `debug` or `release` below it.
    let plain = dir.0.join("other/target");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(dir.0.join("other/Cargo.toml"), "").unwrap();
    assert!(!developer_build(&plain.join("beaver")));
    // A name that only contains `target`.
    let named = dir.0.join("project/targets/debug");
    std::fs::create_dir_all(&named).unwrap();
    assert!(!developer_build(&named.join("beaver")));
}

#[test]
fn only_a_newer_version_is_installed() {
    let dir = TempDir::new();
    let exe = dir.exe();
    for (remote, installs) in [
        ("0.0.2\n", true),
        ("0.1.0", true),
        ("1.0.0\n", true),
        ("0.0.10\n", true),
        ("0.0.1\n", false),
        ("0.0.0\n", false),
    ] {
        let mut fake = Fake::new(NEW_BODY);
        fake.version = remote.to_owned();
        let found = newest(&exe, &fake, ASSET, LOCAL).unwrap();
        assert_eq!(found.is_some(), installs, "{remote:?}");
    }
    // A lower version with a different digest is a rollback: no install.
    let mut fake = Fake::new(NEW_BODY);
    fake.version = "0.0.0\n".to_owned();
    assert_eq!(
        update(&exe, &fake, ASSET, (1, 0, 0), far()).unwrap(),
        Outcome::UpToDate
    );
    assert_eq!(std::fs::read(&exe).unwrap(), OLD_BODY);
}

#[test]
fn a_bad_version_text_is_refused() {
    for text in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "v1.2.3",
        "1.2.3-rc1",
        "1.2.x",
        "1..3",
        " 1.2.3",
        "1.2.3 ",
        "1.2.3\n\n",
        "-1.2.3",
        "+1.2.3",
        "99999999999999999999.0.0",
        "111111111111111111111111111.2.3",
        "1.2.3\r\n",
    ] {
        assert!(
            matches!(parse_version(text), Err(UpdateError::BadVersion)),
            "{text:?}"
        );
    }
    assert_eq!(parse_version("10.20.30\n").unwrap(), (10, 20, 30));
    assert_eq!(parse_version("0.0.1").unwrap(), (0, 0, 1));
    assert_eq!(
        local_version().unwrap(),
        parse_version(env!("CARGO_PKG_VERSION")).unwrap()
    );
    let dir = TempDir::new();
    let exe = dir.exe();
    for version in ["x".to_owned(), "1.0.0\n".to_owned() + &" ".repeat(40)] {
        let mut fake = Fake::new(NEW_BODY);
        fake.version = version;
        let error = update(&exe, &fake, ASSET, LOCAL, far()).unwrap_err();
        assert!(matches!(error, UpdateError::BadVersion));
    }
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
    update(&exe, &Fake::new(NEW_BODY), ASSET, LOCAL, far()).unwrap();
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
    assert!(update(&exe, &fake, ASSET, LOCAL, far()).is_err());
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

#[test]
fn the_base_url_accepts_only_the_local_machine() {
    assert_eq!(base_url(None).unwrap(), DEFAULT_BASE);
    assert_eq!(base_url(Some("")).unwrap(), DEFAULT_BASE);
    assert_eq!(
        base_url(Some("http://127.0.0.1:8000/")).unwrap(),
        "http://127.0.0.1:8000"
    );
    assert!(base_url(Some("http://127.0.0.1")).is_ok());
    assert!(base_url(Some("http://localhost:9/x")).is_ok());
    for bad in [
        "https://example.com/dl",
        "https://127.0.0.1",
        "http://example.com",
        "http://127.0.0.1.example.com",
        "http://localhost.example.com/",
        "http://127.0.0.1@example.com/",
        "ftp://127.0.0.1",
        "http://127.0.0.1/?a=b",
        "http://user:pw@127.0.0.1",
        "file:///etc",
        "not a url",
    ] {
        assert!(
            matches!(base_url(Some(bad)), Err(UpdateError::BadBase)),
            "{bad}"
        );
    }
}
