//! Default location rules. All paths here are invented.

use super::*;

fn env(vars: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        vars.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_owned())
    }
}

fn paths(texts: &[&str]) -> Vec<PathBuf> {
    texts.iter().map(PathBuf::from).collect()
}

fn all(_: &Path) -> bool {
    true
}

const HOMES: &[(&str, &str)] = &[("HOME", "/h"), ("USERPROFILE", "/u")];

/// The locations on Unix and on Windows, with both home variables set.
fn on_both(format: LogFormat) -> [Vec<PathBuf>; 2] {
    [false, true].map(|windows| dirs_with(format, windows, &env(HOMES), &all))
}

#[test]
fn claude_dirs_follow_the_list_or_the_locations_that_exist() {
    let claude = |windows, env: &dyn Fn(&str) -> Option<String>, exists: Exists| {
        dirs_with(LogFormat::ClaudeCode, windows, env, exists)
    };
    let list = env(&[("CLAUDE_CONFIG_DIR", "/a, /b,,"), ("HOME", "/h")]);
    assert_eq!(
        claude(false, &list, &|_| false),
        paths(&["/a/projects", "/b/projects"])
    );
    let xdg = env(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]);
    assert_eq!(
        claude(false, &xdg, &all),
        paths(&["/x/claude/projects", "/h/.claude/projects"])
    );
    let only_home = |p: &Path| p.starts_with("/h/.claude");
    assert_eq!(
        claude(false, &xdg, &only_home),
        paths(&["/h/.claude/projects"])
    );
    assert_eq!(
        on_both(LogFormat::ClaudeCode),
        [
            paths(&["/h/.config/claude/projects", "/h/.claude/projects"]),
            paths(&["/u/.config/claude/projects", "/u/.claude/projects"]),
        ]
    );
    assert!(claude(false, &env(&[]), &all).is_empty());
}

#[test]
fn codex_dirs_are_the_session_directories_that_exist() {
    let codex = |env: &dyn Fn(&str) -> Option<String>, exists: Exists| {
        dirs_with(LogFormat::Codex, false, env, exists)
    };
    let set = env(&[("CODEX_HOME", "/c"), ("HOME", "/h")]);
    assert_eq!(
        codex(&set, &all),
        paths(&["/c/sessions", "/c/archived_sessions"])
    );
    assert!(codex(&set, &|_| false).is_empty());
    assert_eq!(
        on_both(LogFormat::Codex),
        [
            paths(&["/h/.codex/sessions", "/h/.codex/archived_sessions"]),
            paths(&["/u/.codex/sessions", "/u/.codex/archived_sessions"]),
        ]
    );
    let active = |p: &Path| p.ends_with("sessions");
    assert_eq!(codex(&env(HOMES), &active), paths(&["/h/.codex/sessions"]));
    assert!(codex(&env(&[]), &all).is_empty());
}

#[test]
fn command_code_uses_the_home_directory_only() {
    assert_eq!(
        on_both(LogFormat::CommandCode),
        [
            paths(&["/h/.commandcode/projects"]),
            paths(&["/u/.commandcode/projects"]),
        ]
    );
    let get = |env: &dyn Fn(&str) -> Option<String>, exists: Exists| {
        dirs_with(LogFormat::CommandCode, false, env, exists)
    };
    assert!(get(&env(HOMES), &|_| false).is_empty());
    assert!(get(&env(&[]), &all).is_empty());
}

#[test]
fn dsh_uses_dsh_home_unless_it_is_blank() {
    let get = |env: &dyn Fn(&str) -> Option<String>, exists: Exists| {
        dirs_with(LogFormat::DeepSeekHarness, false, env, exists)
    };
    let set = env(&[("DSH_HOME", "/d"), ("HOME", "/h")]);
    assert_eq!(get(&set, &all), paths(&["/d/sessions"]));
    assert!(get(&set, &|_| false).is_empty());
    let blank = env(&[("DSH_HOME", "  "), ("HOME", "/h")]);
    assert_eq!(get(&blank, &all), paths(&["/h/.dsh/sessions"]));
    assert_eq!(
        on_both(LogFormat::DeepSeekHarness),
        [paths(&["/h/.dsh/sessions"]), paths(&["/u/.dsh/sessions"]),]
    );
    assert!(get(&env(&[]), &all).is_empty());
}

#[test]
fn opencode_uses_the_variable_or_the_data_directory() {
    let get =
        |env: &dyn Fn(&str) -> Option<String>| dirs_with(LogFormat::OpenCode, false, env, &all);
    // The data directory is the same kind of path on Windows.
    assert_eq!(
        on_both(LogFormat::OpenCode),
        [
            paths(&["/h/.local/share/opencode/opencode.db"]),
            paths(&["/u/.local/share/opencode/opencode.db"]),
        ]
    );
    let xdg = env(&[("XDG_DATA_HOME", "/x"), ("HOME", "/h")]);
    assert_eq!(get(&xdg), paths(&["/x/opencode/opencode.db"]));
    let absolute = env(&[("OPENCODE_DB", "/o/my.db"), ("HOME", "/h")]);
    assert_eq!(get(&absolute), paths(&["/o/my.db"]));
    let relative = env(&[("OPENCODE_DB", "my.db"), ("XDG_DATA_HOME", "/x")]);
    assert_eq!(get(&relative), paths(&["/x/opencode/my.db"]));
    let memory = env(&[("OPENCODE_DB", ":memory:"), ("HOME", "/h")]);
    assert_eq!(
        get(&memory),
        paths(&["/h/.local/share/opencode/opencode.db"])
    );
    assert!(get(&env(&[])).is_empty());
    assert!(get(&env(&[("OPENCODE_DB", "my.db")])).is_empty());
    assert!(dirs_with(LogFormat::OpenCode, false, &env(HOMES), &|_| false).is_empty());
}

#[test]
fn copilot_uses_copilot_home_or_the_home_directory() {
    let get = |env: &dyn Fn(&str) -> Option<String>, exists: Exists| {
        dirs_with(LogFormat::CopilotCli, false, env, exists)
    };
    let set = env(&[("COPILOT_HOME", "/p"), ("HOME", "/h")]);
    assert_eq!(get(&set, &all), paths(&["/p/session-state"]));
    assert!(get(&set, &|_| false).is_empty());
    assert_eq!(
        on_both(LogFormat::CopilotCli),
        [
            paths(&["/h/.copilot/session-state"]),
            paths(&["/u/.copilot/session-state"]),
        ]
    );
    assert!(get(&env(&[]), &all).is_empty());
}
