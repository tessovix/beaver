//! Program names of made-up commands. No command comes from a real log.

use serde_json::json;

use super::{of_call, program_name};

fn name(command: &str) -> String {
    program_name(command)
}

#[test]
fn the_first_word_is_the_name() {
    assert_eq!(name("cat notes.txt"), "cat");
    assert_eq!(name("  sed -n 1,20p a.rs  "), "sed");
    assert_eq!(name("grep -rn foo src | head -5"), "grep");
    assert_eq!(name("tail"), "tail");
}

#[test]
fn a_path_gives_the_part_after_the_last_slash() {
    assert_eq!(name("/usr/bin/cat a"), "cat");
    assert_eq!(name("./scripts/check.sh --ci"), "check.sh");
    assert_eq!(name("/usr/bin/ x"), "other");
}

#[test]
fn cd_steps_and_assignments_are_skipped() {
    assert_eq!(name("cd /tmp/x && cat a"), "cat");
    assert_eq!(name("cd /tmp/x; ls"), "ls");
    assert_eq!(name("cd /tmp/x ; ls"), "ls");
    assert_eq!(name("cd a && cd b && FOO=1 _BAR=two wc -l"), "wc");
    assert_eq!(name("RUST_LOG=debug cargo test"), "cargo test");
}

#[test]
fn line_breaks_comments_and_redirects_end_a_cd_step() {
    assert_eq!(name("cd /tmp/x\ngrep -n a b"), "grep");
    assert_eq!(name("# look first\n\ncd /tmp/x\nsed -n 1,5p a"), "sed");
    assert_eq!(name("cd /tmp/x 2>/dev/null && git status"), "git status");
    assert_eq!(name("cd /tmp/x >/dev/null; ls"), "ls");
    assert_eq!(name("cd /tmp/x &&\n  cat a"), "cat");
    assert_eq!(name("cd /tmp/x && \\\n  tail -5 a"), "tail");
}

#[test]
fn a_cd_with_no_step_is_the_program() {
    assert_eq!(name("cd /tmp/x"), "cd");
    assert_eq!(name("cd /tmp/x || exit"), "cd");
    assert_eq!(name("cd"), "cd");
}

#[test]
fn a_bad_assignment_name_is_no_assignment() {
    assert_eq!(name("1X=2 cat a"), "other");
    assert_eq!(name("=x cat a"), "other");
}

#[test]
fn some_programs_keep_the_second_word() {
    assert_eq!(name("git diff HEAD~1"), "git diff");
    assert_eq!(name("/usr/bin/git log --oneline"), "git log");
    assert_eq!(name("cargo clippy --all-targets"), "cargo clippy");
    assert_eq!(name("gh pr view 3"), "gh pr");
    assert_eq!(name("python3 -c 'print(1)'"), "python3");
    assert_eq!(name("git -C dir status"), "git");
    assert_eq!(name("git Diff"), "git");
    assert_eq!(name("git"), "git");
    assert_eq!(name("ls diff"), "ls");
}

#[test]
fn a_long_second_word_is_not_kept() {
    assert_eq!(
        name(&format!("git a{}", "b".repeat(20))),
        "git abbbbbbbbbbbbbbbbbbbb"
    );
    assert_eq!(name(&format!("git a{}", "b".repeat(21))), "git");
}

#[test]
fn keywords_and_unclean_words_are_other() {
    for command in [
        "for f in *; do cat $f; done",
        "while true; do sleep 1; done",
        "if [ -f a ]; then cat a; fi",
        "{ cat a; }",
        "( cd x && ls )",
        "",
        "   ",
        "$(cat a)",
        "echo;ls",
        "ca\u{e9}t a",
        &"a".repeat(33),
    ] {
        assert_eq!(name(command), "other", "{command:?}");
    }
    assert_eq!(name(&"a".repeat(32)), "a".repeat(32));
}

#[test]
fn a_secret_in_a_command_never_shows() {
    let secret = "sk-FAKE-0000-SECRET";
    for command in [
        format!("API_KEY={secret} curl -H 'Authorization: {secret}' x"),
        format!("curl -H 'Authorization: Bearer {secret}' https://example.com"),
        format!("cd {secret} && cat file"),
        format!("git push https://user:{secret}@example.com"),
        format!("TOKEN={secret} gh api user"),
        format!("export TOKEN={secret}"),
        format!("echo {secret} | base64"),
    ] {
        let got = name(&command);
        assert!(!got.contains("FAKE"), "{got}");
        assert!(!got.contains("example"), "{got}");
    }
}

#[test]
fn only_a_bash_call_with_a_command_gives_a_name() {
    let call = json!({"input": {"command": "TOKEN=x cat a"}});
    assert_eq!(of_call(&call, "Bash").as_deref(), Some("cat"));
    assert_eq!(of_call(&call, "Read"), None);
    assert_eq!(of_call(&json!({"input": {}}), "Bash"), None);
    assert_eq!(of_call(&json!({"input": {"command": 3}}), "Bash"), None);
}
