//! The pure decision: the kind of a task, and the model that Beaver would pick for it.

use serde::{Deserialize, Serialize};

/// The kind of the task of a subagent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskKind {
    /// Find, list, or read things.
    Search,
    /// Make a summary.
    Summary,
    /// Rename a symbol or a file.
    Rename,
    /// Write documentation or comments.
    Docs,
    /// Write or run tests.
    Test,
    /// Review code or check security.
    Review,
    /// Design or plan.
    Design,
    /// None of the above.
    Other,
}

/// The model that Beaver would pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Advice {
    /// A cheap model is enough.
    Haiku,
    /// A middle model is enough.
    Sonnet,
    /// Keep the model of the main session.
    KeepMain,
}

/// Keywords for each kind. The first row that matches wins, so Review and Design come first.
const RULES: &[(TaskKind, &[&str])] = &[
    (TaskKind::Review, &["review", "audit", "security"]),
    (TaskKind::Design, &["design", "architect", "plan"]),
    (TaskKind::Rename, &["rename"]),
    (TaskKind::Test, &["test"]),
    (TaskKind::Docs, &["doc", "readme", "comment"]),
    (TaskKind::Summary, &["summar"]),
    (
        TaskKind::Search,
        &["find", "search", "grep", "list", "explore"],
    ),
];

/// The kind of a task. The match is on lowercase keywords. The function keeps no text.
pub fn classify(description: &str, subagent_type: &str) -> TaskKind {
    let text = format!("{description} {subagent_type}").to_lowercase();
    // A keyword must start a word, so that "latest" is not a test and "explain" is not a plan.
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    RULES
        .iter()
        .find(|(_, keys)| {
            keys.iter()
                .any(|key| words.iter().any(|word| word.starts_with(key)))
        })
        .map_or(TaskKind::Other, |(kind, _)| *kind)
}

/// The advice for a task. A model that the caller set stays. Risky or unknown work never goes
/// below the main model.
pub fn advise(kind: TaskKind, explicit_model: Option<&str>) -> Advice {
    if explicit_model.is_some() {
        return Advice::KeepMain;
    }
    match kind {
        TaskKind::Search | TaskKind::Summary | TaskKind::Rename | TaskKind::Docs => Advice::Haiku,
        TaskKind::Test => Advice::Sonnet,
        TaskKind::Review | TaskKind::Design | TaskKind::Other => Advice::KeepMain,
    }
}
