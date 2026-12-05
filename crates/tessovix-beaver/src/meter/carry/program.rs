//! The program name of a `Bash` command. A command can hold a secret, so the name holds the
//! program only, never an argument.
//!
//! Rules:
//! - Leading `cd <word> &&`, `cd <word>;`, and `NAME=value` assignments are skipped.
//! - The name is the first word after its last `/`.
//! - For some programs (`git`, `cargo`, ...) a second word in lower case is part of the name.
//! - Each word must match `[A-Za-z0-9._+-]{1,32}`. Another word or a shell keyword gives `other`.

use std::str::SplitWhitespace;

use serde_json::Value;

/// The group of a command that gives no clean name.
pub(in crate::meter) const OTHER: &str = "other";
/// The tool name whose input holds a shell command.
const BASH: &str = "Bash";
/// The programs whose second word is part of the name.
const WITH_SUBCOMMAND: [&str; 11] = [
    "git", "cargo", "gh", "npm", "npx", "docker", "kubectl", "python3", "python", "uv", "go",
];
/// Shell words that start a compound command. They are no program.
const KEYWORDS: [&str; 8] = ["for", "while", "until", "if", "case", "select", "{", "("];
/// The longest word of a name.
const MAX_WORD_CHARS: usize = 32;
/// The longest second word of a name.
const MAX_SUBCOMMAND_CHARS: usize = 21;

/// The program name of the `Bash` call `block`. `None` for another tool or a call with no
/// command.
pub(in crate::meter) fn of_call(block: &Value, name: &str) -> Option<String> {
    if name != BASH {
        return None;
    }
    let command = block.get("input")?.get("command")?.as_str()?;
    Some(program_name(command))
}

/// The program name of `command`, or `other`.
pub(in crate::meter) fn program_name(command: &str) -> String {
    let steps = as_one_line(command);
    let mut words = skip_prefixes(steps.split_whitespace());
    let Some(first) = words.next() else {
        return OTHER.to_owned();
    };
    let program = first.rsplit_once('/').map_or(first, |(_, last)| last);
    if !is_clean_word(program) || KEYWORDS.contains(&program) {
        return OTHER.to_owned();
    }
    if WITH_SUBCOMMAND.contains(&program)
        && let Some(sub) = words.next().filter(|w| is_subcommand(w))
    {
        return format!("{program} {sub}");
    }
    program.to_owned()
}

/// The words after the leading `cd` steps and variable assignments.
fn skip_prefixes(mut words: SplitWhitespace<'_>) -> SplitWhitespace<'_> {
    loop {
        let mut ahead = words.clone();
        match ahead.next() {
            Some("cd") => {
                let Some(dir) = ahead.next() else {
                    return words;
                };
                let ends_step =
                    (dir.len() > 1 && dir.ends_with(';')) || ends_after_redirects(&mut ahead);
                if !ends_step {
                    return words;
                }
            }
            Some(word) if is_assignment(word) => {}
            _ => return words,
        }
        words = ahead;
    }
}

/// True if `word` is `NAME=value` with `NAME` as `[A-Za-z_][A-Za-z0-9_]*`.
/// The command with each line break as a `;` step end. Empty lines and comment lines are
/// left out. A line that ends with `&&`, `||`, `|`, or `\\` goes on in the next line.
fn as_one_line(command: &str) -> String {
    let mut out = String::with_capacity(command.len());
    let mut goes_on = false;
    for line in command
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        if !out.is_empty() && !goes_on {
            out.push_str(" ;");
        }
        goes_on = ["&&", "||", "|", "\\"]
            .iter()
            .any(|end| line.ends_with(end));
        out.push(' ');
        out.push_str(line.trim_end_matches('\\'));
    }
    out
}

/// True if the next words are redirects and then a step end (`&&` or `;`).
fn ends_after_redirects(words: &mut SplitWhitespace<'_>) -> bool {
    for word in words.by_ref() {
        if matches!(word, "&&" | ";") {
            return true;
        }
        if !is_redirect(word) {
            return false;
        }
        if word.ends_with(';') {
            return true;
        }
    }
    false
}

/// True for a redirect word after `cd`, as in `cd dir 2>/dev/null &&`.
fn is_redirect(word: &str) -> bool {
    word.trim_start_matches(|c: char| c.is_ascii_digit())
        .starts_with('>')
}

fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// True if `word` matches `[A-Za-z0-9._+-]{1,32}`.
fn is_clean_word(word: &str) -> bool {
    (1..=MAX_WORD_CHARS).contains(&word.len())
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// True if `word` matches `[a-z][a-z0-9-]{0,20}`.
fn is_subcommand(word: &str) -> bool {
    let mut chars = word.chars();
    word.len() <= MAX_SUBCOMMAND_CHARS
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests;
