#![allow(clippy::unwrap_used, reason = "test code")]
//! The classifier v2: a labeled table of invented calls.

use super::*;

struct Row {
    description: &'static str,
    prompt: &'static str,
    agent: &'static str,
    background: bool,
    kind: TaskKind,
}

const fn row(
    description: &'static str,
    prompt: &'static str,
    agent: &'static str,
    background: bool,
    kind: TaskKind,
) -> Row {
    Row {
        description,
        prompt,
        agent,
        background,
        kind,
    }
}

fn table() -> Vec<Row> {
    use TaskKind::*;
    vec![
        row(
            "Look at the parser",
            "Read the parser files and tell me the entry points.",
            "Explore",
            false,
            Search,
        ),
        row(
            "Map the module",
            "Show how the widget module is laid out.",
            "Explore",
            true,
            Search,
        ),
        row(
            "Make a roadmap",
            "Order the steps for the new queue.",
            "Plan",
            false,
            Design,
        ),
        row(
            "Answer a question",
            "How do I set a hook?",
            "claude-code-guide",
            false,
            Other,
        ),
        row(
            "Set the status line",
            "Show the branch name.",
            "statusline-setup",
            false,
            Other,
        ),
        row(
            "Find the callers",
            "List each call of load_widget in the crate.",
            "general-purpose",
            false,
            Search,
        ),
        row(
            "Grep the logs",
            "Search for the word timeout in the sample folder.",
            "general-purpose",
            false,
            Search,
        ),
        row(
            "Check usage",
            "Find where the Foo type is used and list the files.",
            "general-purpose",
            false,
            Search,
        ),
        row(
            "Summarize the module",
            "Write a short summary of what the queue does.",
            "general-purpose",
            false,
            Summary,
        ),
        row(
            "Summarise changes",
            "Give a summary of the last five changes.",
            "general-purpose",
            true,
            Summary,
        ),
        row(
            "Rename the helper",
            "Rename old_name to new_name in all files.",
            "general-purpose",
            false,
            Rename,
        ),
        row(
            "Rename a constant",
            "Change the constant name from A to B.",
            "general-purpose",
            false,
            Rename,
        ),
        row(
            "Update the README",
            "Add an install section to the readme.",
            "general-purpose",
            false,
            Docs,
        ),
        row(
            "Add doc comments",
            "Add a doc comment to each public item.",
            "general-purpose",
            false,
            Docs,
        ),
        row(
            "Write comments",
            "Explain each step with a short comment.",
            "general-purpose",
            false,
            Docs,
        ),
        row(
            "Write unit tests",
            "Add tests for the parser.",
            "general-purpose",
            false,
            Test,
        ),
        row(
            "Run the tests",
            "Run the test suite and report the failures.",
            "general-purpose",
            true,
            Test,
        ),
        row(
            "Security audit",
            "Look for injection faults.",
            "general-purpose",
            false,
            Review,
        ),
        row(
            "Review the change",
            "Review the diff for faults.",
            "general-purpose",
            false,
            Review,
        ),
        row(
            "Check it",
            "Do a security review of the login code and list the issues.",
            "general-purpose",
            false,
            Review,
        ),
        row(
            "Design the API",
            "Propose the shape of the public API.",
            "general-purpose",
            false,
            Design,
        ),
        row(
            "Think it over",
            "Design a cache and list the options.",
            "general-purpose",
            false,
            Design,
        ),
        row(
            "Find and fix the crash",
            "Find the cause and fix the crash in the loader.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "Implement the feature",
            "Implement the retry option and list the files you change.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "Do the work",
            "Write code for the new function and add it to the module.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "List the bugs and patch them",
            "Find each bug and patch it.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "Look and refactor",
            "Search for long functions and refactor them.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "Handle it",
            "Fix the failing build.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "Do the task",
            "Implement the change. Then update the documentation.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "Fix the latest bug",
            "Explain the flow first.",
            "general-purpose",
            false,
            Other,
        ),
        row(
            "Explain the flow",
            "How does the loader work?",
            "general-purpose",
            false,
            Other,
        ),
        row("Do it", "", "general-purpose", false, Other),
        row(
            "Do it",
            "Please list the files in the folder.",
            "general-purpose",
            false,
            Search,
        ),
        row(
            "Check the output",
            "Summarize the build log for me.",
            "my-agent",
            false,
            Summary,
        ),
    ]
}

#[test]
fn classify_table() {
    let rows = table();
    assert!(rows.len() >= 30);
    let mut wrong = Vec::new();
    for item in &rows {
        let kind = classify(&TaskInput {
            description: item.description,
            prompt: item.prompt,
            subagent_type: item.agent,
            run_in_background: item.background,
        });
        if kind != item.kind {
            wrong.push(format!("{} -> {kind:?}", item.description));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
