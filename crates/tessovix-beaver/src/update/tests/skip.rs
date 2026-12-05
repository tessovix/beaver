//! The tests of the skip rules.

#![allow(clippy::unwrap_used, reason = "test code")]

use super::*;
#[cfg(unix)]
use crate::update::skip::mode_is_shared;
use crate::update::skip::{developer_build, effective_uid};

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
