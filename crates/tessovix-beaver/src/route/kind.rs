//! The pure classifier: the kind of a task. It reads text in memory and keeps none of it.

use super::classify::TaskKind;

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

/// Words that show a change of code. A task with one of them is not mechanical.
const EDIT_WORDS: &[&str] = &[
    "implement",
    "fix",
    "edit",
    "refactor",
    "modify",
    "patch",
    "rewrite",
    "debug",
];
/// A word that makes "write" mean code.
const CODE_WORDS: &[&str] = &["code", "function", "feature", "class", "script"];
/// The most characters of the prompt that the classifier reads.
pub const PROMPT_HEAD_CHARS: usize = 300;
/// A prompt of more than this many characters is long work, not a mechanical task.
const LONG_PROMPT_CHARS: usize = 2000;
/// A background task with a prompt of more than this many characters is heavy.
const BACKGROUND_PROMPT_CHARS: usize = 800;

/// What the classifier reads. All fields stay in memory.
#[derive(Debug, Clone, Copy, Default)]
pub struct TaskInput<'a> {
    /// The short description of the call.
    pub description: &'a str,
    /// The prompt of the call.
    pub prompt: &'a str,
    /// The agent type of the call.
    pub subagent_type: &'a str,
    /// True if the call runs in the background.
    pub run_in_background: bool,
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The first rule kind that has a keyword at the start of a word. "latest" is not a test.
fn match_kind(words: &[String], only_risky: bool) -> Option<TaskKind> {
    RULES
        .iter()
        .filter(|(kind, _)| !only_risky || matches!(kind, TaskKind::Review | TaskKind::Design))
        .find(|(_, keys)| {
            keys.iter()
                .any(|key| words.iter().any(|word| word.starts_with(key)))
        })
        .map(|(kind, _)| *kind)
}

fn edits_code(words: &[String]) -> bool {
    let has = |list: &[&str], word: &String| list.iter().any(|key| word.starts_with(key));
    // "write" shows code when a code word follows it in the next two words.
    let writes_code = words.iter().enumerate().any(|(index, word)| {
        word == "write"
            && words
                .iter()
                .skip(index + 1)
                .take(2)
                .any(|next| has(CODE_WORDS, next))
    });
    writes_code || words.iter().any(|word| has(EDIT_WORDS, word))
}

fn is_mechanical(kind: TaskKind) -> bool {
    matches!(
        kind,
        TaskKind::Search | TaskKind::Summary | TaskKind::Rename | TaskKind::Docs
    )
}

/// The kind of a task. The built-in agent types decide first. Review and Design win over the
/// rest. A mechanical kind becomes Other when the task edits code or the prompt is long.
pub fn classify(input: &TaskInput) -> TaskKind {
    match input.subagent_type {
        "Explore" => return TaskKind::Search,
        "Plan" => return TaskKind::Design,
        "claude-code-guide" | "statusline-setup" => return TaskKind::Other,
        _ => {}
    }
    let head: String = input.prompt.chars().take(PROMPT_HEAD_CHARS).collect();
    let description = words(input.description);
    let head = words(&head);
    let mut all = description.clone();
    all.extend(head.iter().cloned());
    if let Some(kind) = match_kind(&all, true) {
        return kind;
    }
    let from_description = match_kind(&description, false);
    let kind = from_description
        .or_else(|| match_kind(&head, false))
        .unwrap_or(TaskKind::Other);
    // The description names the work. A kind that only the prompt shows does not hide an edit.
    if from_description.is_none() && is_mechanical(kind) && edits_code(&all) {
        return TaskKind::Other;
    }
    if !is_mechanical(kind) {
        return kind;
    }
    let prompt_chars = input.prompt.chars().count();
    let heavy = prompt_chars > LONG_PROMPT_CHARS
        || (input.run_in_background && prompt_chars > BACKGROUND_PROMPT_CHARS);
    // Rename and Docs are code edits by name, so only Search and Summary lose by an edit word.
    let edit_blocks = matches!(kind, TaskKind::Search | TaskKind::Summary) && edits_code(&all);
    if heavy || edit_blocks {
        return TaskKind::Other;
    }
    kind
}
