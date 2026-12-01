use super::base_url;

#[test]
fn https_and_loopback_http_are_permitted_with_no_final_slash() {
    for (given, saved) in [
        ("https://api.example.com", "https://api.example.com"),
        ("https://api.example.com/", "https://api.example.com"),
        ("https://example.com/api//", "https://example.com/api"),
        (
            "https://Example.COM:8443/api",
            "https://example.com:8443/api",
        ),
        ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
        ("http://[::1]:8080/x/", "http://[::1]:8080/x"),
        ("http://localhost", "http://localhost"),
    ] {
        assert_eq!(base_url(given).ok().as_deref(), Some(saved), "{given}");
        // The saved form passes the rule without a change.
        assert_eq!(base_url(saved).ok().as_deref(), Some(saved), "{saved}");
    }
}

#[test]
fn each_final_v1_segment_goes_away() {
    for (given, saved) in [
        ("https://openrouter.ai/api/v1/", "https://openrouter.ai/api"),
        ("https://openrouter.ai/api/v1", "https://openrouter.ai/api"),
        ("https://api.example.com/v1", "https://api.example.com"),
        ("https://example.com/api/v1/v1", "https://example.com/api"),
        ("https://example.com/v1//v1//", "https://example.com"),
        ("http://127.0.0.1:8080/v1", "http://127.0.0.1:8080"),
        ("https://example.com/v10", "https://example.com/v10"),
        ("https://example.com/api/av1", "https://example.com/api/av1"),
        ("https://example.com/v1/api", "https://example.com/v1/api"),
        ("https://v1", "https://v1"),
        ("https://v1/v1", "https://v1"),
    ] {
        assert_eq!(base_url(given).ok().as_deref(), Some(saved), "{given}");
        assert_eq!(base_url(saved).ok().as_deref(), Some(saved), "{saved}");
    }
}

#[test]
fn each_other_address_is_refused() {
    let long = format!("https://example.com/{}", "a".repeat(2048));
    for bad in [
        "",
        "example.com",
        "https://",
        "https:///path",
        "https:example.com",
        "ftp://example.com",
        "file:///etc/hosts",
        "http://example.com",
        "http://192.168.1.2",
        "http://0.0.0.0:1",
        "http://127.0.0.2",
        "http://localhost.example.com",
        "http://127.0.0.1.example.com",
        "http://host.docker.internal",
        "http://[::ffff:127.0.0.1]",
        "https://user@example.com",
        "https://user:pass@example.com",
        "https://@example.com",
        "http://localhost@example.com",
        "https://example.com?a=1",
        "https://example.com?",
        "https://example.com#part",
        "https://example.com#",
        "https://exa mple.com",
        " https://example.com",
        "https://example.com\n",
        "https://exam\tple.com",
        "http://localhost\\@example.com",
        long.as_str(),
    ] {
        assert!(base_url(bad).is_err(), "{bad:?}");
    }
}
