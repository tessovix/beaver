use super::*;

fn set(flag: Option<u16>, env: Option<&str>) -> Result<Option<Override>, PortError> {
    override_of(flag, PROXY_PORT_VAR, env.map(str::to_owned))
}

fn flag(port: u16) -> Override {
    Override {
        port,
        source: Source::Flag,
    }
}

fn environment(port: u16) -> Override {
    Override {
        port,
        source: Source::Environment,
    }
}

#[test]
fn the_flag_wins_over_the_environment_and_the_file() {
    for (given, env, over, used) in [
        (Some(5001), Some("5002"), Some(flag(5001)), 5001),
        (Some(5001), None, Some(flag(5001)), 5001),
        (None, Some("5002"), Some(environment(5002)), 5002),
        (None, Some(""), None, 5003),
        (None, None, None, 5003),
    ] {
        let result = set(given, env).unwrap();
        assert_eq!(result, over, "{given:?} {env:?}");
        assert_eq!(effective(result, 5003), used, "{given:?} {env:?}");
    }
}

#[test]
fn a_bad_variable_is_an_error_unless_a_flag_wins() {
    for bad in ["x", "0", "1023", "65536", "-1", "5000 ", "127.0.0.1:5000"] {
        let error = set(None, Some(bad)).unwrap_err().to_string();
        assert!(error.contains("BEAVER_PORT"), "{bad}: {error}");
        assert_eq!(set(Some(5001), Some(bad)).unwrap(), Some(flag(5001)));
    }
    for good in ["1024", "65535"] {
        assert!(set(None, Some(good)).unwrap().is_some(), "{good}");
    }
}

#[test]
fn the_addresses_are_on_this_machine() {
    assert_eq!(local_listen(4000), "127.0.0.1:4000");
    assert_eq!(local_url(4100), "http://127.0.0.1:4100");
}
