//! Configured MCP names. All data here is invented, in a temp dir.

use std::fs;
use std::path::{Path, PathBuf};

use super::{configured_servers, plugin_enabled, read_file};

const FAKE_TOKEN: &str = "tok-FAKE-0123456789-secret";

fn temp_home() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("beaver-mcp-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(dir.join(".claude/plugins")).unwrap();
    dir
}

fn write(home: &Path, name: &str, text: &str) {
    let path = home.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn names(home: &Path) -> Vec<String> {
    configured_servers(home, &read_file).into_iter().collect()
}

#[test]
fn reads_top_project_and_settings_servers() {
    let home = temp_home();
    let claude = format!(
        r#"{{"mcpServers":{{"alpha":{{"env":{{"KEY":"{FAKE_TOKEN}"}}}}}},
        "projects":{{"/x":{{"mcpServers":{{"beta":{{"url":"http://h/{FAKE_TOKEN}"}}}}}},"/y":{{}}}}}}"#
    );
    write(&home, ".claude.json", &claude);
    write(
        &home,
        ".claude/settings.json",
        r#"{"mcpServers":{"gamma":{}}}"#,
    );
    assert_eq!(names(&home), ["alpha", "beta", "gamma"]);
    assert!(!format!("{:?}", names(&home)).contains(FAKE_TOKEN));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn enabled_plugin_servers_get_the_plugin_name() {
    let home = temp_home();
    let plugin = home.join("cache/tools");
    write(
        &home,
        ".claude/settings.json",
        r#"{"enabledPlugins":{"tools@market":true,"off@market":false}}"#,
    );
    let installed = format!(
        r#"{{"plugins":{{"tools@market":[{{"installPath":{:?}}}],"off@market":[{{"installPath":{:?}}}]}}}}"#,
        plugin.to_str().unwrap(),
        home.join("cache/off").to_str().unwrap()
    );
    write(&home, ".claude/plugins/installed_plugins.json", &installed);
    write(
        &home,
        "cache/tools/.mcp.json",
        r#"{"mcpServers":{"files":{}}}"#,
    );
    write(
        &home,
        "cache/off/.mcp.json",
        r#"{"mcpServers":{"hidden":{}}}"#,
    );
    assert_eq!(names(&home), ["plugin_tools_files"]);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn plugin_file_without_wrapper_lists_top_keys() {
    let home = temp_home();
    write(
        &home,
        ".claude/settings.json",
        r#"{"enabledPlugins":{"p@m":true}}"#,
    );
    let installed = format!(
        r#"{{"plugins":{{"p@m":[{{"installPath":{:?}}}]}}}}"#,
        home.join("p").to_str().unwrap()
    );
    write(&home, ".claude/plugins/installed_plugins.json", &installed);
    write(&home, "p/.mcp.json", r#"{"srv":{"command":"x"}}"#);
    assert_eq!(names(&home), ["plugin_p_srv"]);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn invalid_or_missing_files_give_no_names() {
    let home = temp_home();
    assert!(names(&home).is_empty());
    write(&home, ".claude.json", "{not json");
    write(&home, ".claude/settings.json", "[1,2");
    assert!(names(&home).is_empty());
    fs::remove_dir_all(home).unwrap();
}

fn enabled(home: &Path) -> bool {
    plugin_enabled(home, &read_file)
}

#[test]
fn plugin_is_enabled_only_with_a_true_beaver_key() {
    let home = temp_home();
    write(
        &home,
        ".claude/settings.json",
        r#"{"enabledPlugins":{"beaver@tessovix":true,"other@x":false}}"#,
    );
    assert!(enabled(&home));
    write(
        &home,
        ".claude/settings.json",
        r#"{"enabledPlugins":{"beaver@tessovix":false,"beaverx@y":true}}"#,
    );
    assert!(!enabled(&home));
}

#[test]
fn plugin_is_off_for_a_missing_or_invalid_file() {
    let home = temp_home();
    assert!(!enabled(&home));
    write(&home, ".claude/settings.json", "{not json");
    assert!(!enabled(&home));
}
