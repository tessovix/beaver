use axum::http::Version;

use super::*;

#[test]
fn a_loopback_listener_and_a_container_need_the_check() {
    for (ip, native) in [
        ("127.0.0.1", true),
        ("127.0.0.2", true),
        ("::1", true),
        ("::ffff:127.0.0.1", true),
        // A native listener on another address keeps each name.
        ("0.0.0.0", false),
        ("::", false),
        ("192.0.2.1", false),
    ] {
        let ip = ip.parse().unwrap();
        assert_eq!(applies(ip, false), native, "{ip}");
        assert!(applies(ip, true), "{ip}");
    }
}

#[test]
fn only_the_local_names_are_local() {
    for good in [
        "127.0.0.1",
        "127.0.0.1:4000",
        "127.0.0.1:1",
        "localhost",
        "LocalHost:80",
        "[::1]",
        "[::1]:4000",
    ] {
        assert!(is_local_name(good), "{good}");
    }
    for bad in [
        "",
        "evil.example",
        "evil.example:4000",
        "127.0.0.1.evil.example",
        "localhost.evil.example:80",
        "localhost.",
        "127.0.0.2",
        "0.0.0.0:4000",
        "::1",
        "[::2]",
        "[::1]x",
        "[::1].evil.example",
        "127.0.0.1:",
        "127.0.0.1:x",
        "127.0.0.1:80:80",
        "user@127.0.0.1",
        "127.0.0.1@evil.example",
        " localhost",
        "beaver:4000",
        "host.docker.internal:4000",
    ] {
        assert!(!is_local_name(bad), "{bad}");
    }
}

#[test]
fn a_request_needs_one_local_host() {
    let v1 = Version::HTTP_11;
    let local = "127.0.0.1:1";
    let evil = "evil.example";
    assert!(allowed(v1, None, &[local]));
    assert!(allowed(v1, Some(local), &[local]));
    // HTTP/2 names the host in the target of the request.
    assert!(allowed(Version::HTTP_2, Some(local), &[]));
    assert!(allowed(Version::HTTP_2, Some(local), &[local]));
    for (version, target, hosts) in [
        (v1, None, vec![]),
        (v1, None, vec![evil]),
        (v1, None, vec![local, local]),
        (v1, None, vec![local, evil]),
        // HTTP/1 needs the header also with a full URL as the target.
        (v1, Some(local), vec![]),
        (v1, Some(evil), vec![local]),
        (v1, Some(local), vec![evil]),
        (Version::HTTP_10, None, vec![]),
        (Version::HTTP_2, None, vec![]),
        (Version::HTTP_2, Some(evil), vec![]),
        (Version::HTTP_2, Some(evil), vec![local]),
        (Version::HTTP_2, Some(local), vec![evil]),
        (Version::HTTP_2, Some(local), vec![local, local]),
    ] {
        assert!(
            !allowed(version, target, &hosts),
            "{version:?} {target:?} {hosts:?}"
        );
    }
}
