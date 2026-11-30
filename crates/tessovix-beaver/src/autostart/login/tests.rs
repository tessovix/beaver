use super::*;

#[test]
fn the_login_steps_never_start_or_stop_a_process() {
    for on in [true, false] {
        for step in systemd_steps(on) {
            for word in step.iter() {
                assert!(
                    !["--now", "start", "stop", "restart", "try-restart", "kill"].contains(word),
                    "{word}"
                );
            }
        }
    }
    assert_eq!(
        systemd_steps(true),
        [&["daemon-reload"][..], &["enable", "beaver.service"][..]]
    );
    assert_eq!(
        systemd_steps(false),
        [&["disable", "beaver.service"][..], &["daemon-reload"][..]]
    );
}

#[test]
fn the_answer_of_systemctl_gives_the_state() {
    for on in ["enabled\n", "enabled-runtime\n"] {
        assert_eq!(parse_is_enabled(on), Some(true), "{on}");
    }
    for off in ["disabled\n", "not-found\n", "masked\n", "linked\n"] {
        assert_eq!(parse_is_enabled(off), Some(false), "{off}");
    }
    // No answer: for example, no user service manager.
    assert_eq!(parse_is_enabled("  \n"), None);
}

#[test]
fn the_registry_query_names_the_run_entry() {
    let args = reg_query_args();
    assert_eq!(args[0], "query");
    assert!(args.windows(2).any(|w| w == ["/v", "Beaver"]));
}
