//! The group name of a tool: a built-in tool, an MCP tool, or another tool.

/// Group name of the MCP tools.
const MCP_GROUP: &str = "mcp tool";
/// Group name of the tools that are not built in.
const OTHER_GROUP: &str = "other";
/// Prefix of the name of an MCP tool.
const MCP_PREFIX: &str = "mcp__";
/// The tool names of the agents that the output shows as they are.
const BUILT_IN: [&str; 19] = [
    "Agent",
    "AskUserQuestion",
    "Bash",
    "BashOutput",
    "Edit",
    "ExitPlanMode",
    "Glob",
    "Grep",
    "KillShell",
    "LS",
    "MultiEdit",
    "NotebookEdit",
    "NotebookRead",
    "Read",
    "Task",
    "TodoWrite",
    "WebFetch",
    "WebSearch",
    "Write",
];

/// The group name of a tool name.
pub(super) fn group_name(name: &str) -> &str {
    if BUILT_IN.contains(&name) {
        return name;
    }
    if name.starts_with(MCP_PREFIX) {
        return MCP_GROUP;
    }
    OTHER_GROUP
}
