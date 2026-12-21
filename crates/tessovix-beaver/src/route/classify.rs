//! The kinds of task and the advice. The functions are in `kind.rs` and `advice.rs`.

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
