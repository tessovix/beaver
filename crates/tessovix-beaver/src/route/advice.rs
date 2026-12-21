//! The advice: the model that Beaver would pick for a kind of task.

use super::classify::{Advice, TaskKind};

/// The agent types whose model the call sets. Any other type has a definition that can set its
/// own model, and Beaver cannot see it, so it never changes.
const ADVISED_AGENTS: &[&str] = &["general-purpose", "Explore"];

/// The advice for a task. `agent` is the name from `agent_name`. Review, Design, and Other never go below the main model. A model of
/// `haiku`, `opus`, or `fable` stays. A model `sonnet` is a habit of the caller, so a mechanical
/// task still goes to Haiku.
pub fn advise(kind: TaskKind, agent: &str, explicit_model: Option<&str>) -> Advice {
    if !ADVISED_AGENTS.contains(&agent) {
        return Advice::KeepMain;
    }
    let mechanical = matches!(
        kind,
        TaskKind::Search | TaskKind::Summary | TaskKind::Rename | TaskKind::Docs
    );
    match explicit_model {
        Some("sonnet") if mechanical => Advice::Haiku,
        Some(_) => Advice::KeepMain,
        None if mechanical => Advice::Haiku,
        None if kind == TaskKind::Test => Advice::Sonnet,
        None => Advice::KeepMain,
    }
}
