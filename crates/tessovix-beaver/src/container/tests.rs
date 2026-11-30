use std::io;

use super::*;

const MOUNTINFO_TEXT: &str = "\
701 633 0:61 / / ro,relatime master:305 - overlay overlay rw
702 701 0:64 / /proc rw,nosuid - proc proc rw
733 701 8:48 /home/u/.codex /home/beaver/.codex rw,relatime - ext4 /dev/sdd rw
734 701 8:48 /v/_data /home/beaver/.config/beaver rw,relatime shared:1 master:2 - ext4 /dev/sdd rw
735 701 8:48 /a /home/beaver/with\\040space\\011tab\\134slash rw - ext4 /dev/sdd rw
short line
";

fn detect(value: Option<&str>, marker: Option<&str>) -> Result<Place, NotAContainer> {
    detect_with(
        value,
        &|path| marker.is_some_and(|marker| path == Path::new(marker)),
        &|| Ok(MOUNTINFO_TEXT.to_owned()),
    )
}

fn container(mounts: &[&str]) -> Place {
    Place::Container {
        mounts: mounts.iter().map(PathBuf::from).collect(),
    }
}

#[test]
fn only_the_value_1_selects_container_mode() {
    for value in [None, Some(""), Some("0"), Some("true"), Some("1 ")] {
        for marker in [None, Some("/.dockerenv")] {
            assert_eq!(detect(value, marker), Ok(Place::Native), "{value:?}");
        }
    }
}

#[test]
fn container_mode_needs_a_marker_file() {
    for marker in ["/.dockerenv", "/run/.containerenv"] {
        let place = detect(Some("1"), Some(marker)).unwrap();
        assert!(place.is_container(), "{marker}");
    }
    for marker in [None, Some("/etc/hostname"), Some("/run/.dockerenv")] {
        let error = detect(Some("1"), marker).unwrap_err().to_string();
        assert!(error.contains("BEAVER_CONTAINER"), "{error}");
    }
}

#[test]
fn a_failed_read_of_the_mounts_manages_nothing() {
    let place = detect_with(Some("1"), &|_| true, &|| {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    })
    .unwrap();
    assert_eq!(place, container(&[]));
    assert!(!place.manages(Path::new("/home/beaver/.codex/config.toml")));
}

#[test]
fn the_parser_reads_each_mount_point_with_escapes() {
    let points = mount_points(MOUNTINFO_TEXT);
    let want = [
        "/",
        "/proc",
        "/home/beaver/.codex",
        "/home/beaver/.config/beaver",
        "/home/beaver/with space\ttab\\slash",
    ];
    assert_eq!(points, want.map(PathBuf::from));
    assert!(mount_points("").is_empty());
}

#[test]
fn a_bad_escape_stays_as_it_is() {
    for text in [r"/a\", r"/a\04", r"/a\999", r"/a\x41", r"/a\777"] {
        assert_eq!(unescape(text), PathBuf::from(text), "{text}");
    }
    assert_eq!(unescape(r"/a\012b"), PathBuf::from("/a\nb"));
}

#[test]
fn a_file_is_managed_when_its_directory_or_an_ancestor_is_mounted() {
    let file = Path::new("/home/beaver/.config/opencode/opencode.json");
    for mount in [
        "/home/beaver/.config/opencode",
        "/home/beaver/.config",
        "/home/beaver",
        "/home",
    ] {
        assert!(container(&[mount]).manages(file), "{mount}");
    }
    for mount in [
        "/",
        "/home/beaver/.config/beaver",
        "/home/beaver/.config/opencode/opencode.json",
        "/home/beaver/.config/opencode/plugins",
        "/home/beaver/.conf",
        "/other",
    ] {
        assert!(!container(&[mount]).manages(file), "{mount}");
    }
    // The log mount of the default setup does not manage the settings of Claude Code.
    let logs = container(&["/", "/home/beaver/.claude/projects"]);
    assert!(!logs.manages(Path::new("/home/beaver/.claude/settings.json")));
    assert!(!container(&[""]).manages(Path::new("relative/file")));
}

#[test]
fn a_native_program_manages_each_file() {
    assert!(Place::Native.manages(Path::new("/anything")));
    assert!(!Place::default().is_container());
}

#[test]
fn only_a_container_listens_on_all_addresses() {
    assert_eq!(Place::Native.listen(4000), "127.0.0.1:4000");
    assert_eq!(container(&[]).listen(4000), "0.0.0.0:4000");
}
