//! Unused MCP servers. All names here are invented.

use std::collections::BTreeSet;

use super::{UnusedMcp, unused_servers};

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn server_with_calls_is_not_listed() {
    let configured = set(&["alpha", "beta"]);
    let unused = unused_servers(&configured, ["mcp__alpha__search", "Bash"]);
    assert_eq!(unused, ["beta"]);
}

#[test]
fn plugin_style_name_maps_to_its_server() {
    let configured = set(&["plugin_tools_files", "plugin_tools_web"]);
    let unused = unused_servers(&configured, ["mcp__plugin_tools_files__read"]);
    assert_eq!(unused, ["plugin_tools_web"]);
}

#[test]
fn result_is_sorted_and_empty_when_all_are_used() {
    let configured = set(&["zeta", "alpha", "mid"]);
    assert_eq!(unused_servers(&configured, []), ["alpha", "mid", "zeta"]);
    let calls = ["mcp__zeta__a", "mcp__alpha__a", "mcp__mid__a"];
    assert!(unused_servers(&configured, calls).is_empty());
    assert!(UnusedMcp::new(Vec::new()).is_none());
}

#[test]
fn name_with_a_dot_matches_its_normalized_form() {
    let configured = set(&["my.server"]);
    assert!(unused_servers(&configured, ["mcp__my_server__go"]).is_empty());
}

#[test]
fn name_with_control_character_is_dropped() {
    let configured = set(&["bad\u{1b}[31m", "good"]);
    assert_eq!(unused_servers(&configured, []), ["good"]);
}

#[test]
fn prefix_of_a_name_is_not_a_match() {
    let configured = set(&["alp"]);
    assert_eq!(unused_servers(&configured, ["mcp__alpha__x"]), ["alp"]);
}
