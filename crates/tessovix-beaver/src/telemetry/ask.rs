//! The question of the first start, in a terminal.

use std::io::{self, BufRead, Write};

use super::switch::Answer;
use crate::settings::Settings;

#[cfg(test)]
mod tests;

/// The text before the question: what is sent, and where to see it.
fn text() -> String {
    format!(
        "{}\nRun `beaver telemetry show` to see it.\nShare anonymous usage numbers to improve \
         Beaver? [y/N] ",
        super::SUMMARY
    )
}

fn is_yes(line: &str) -> bool {
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Asks the question if the user must answer and `is_terminal` is true. With no terminal it
/// prints nothing and keeps the answer. Enter, or any text except `y` or `yes`, means no. If the
/// input ends before an answer, the answer stays unset. Returns true if the caller must save the
/// settings.
pub fn ask_if_due(
    settings: &mut Settings,
    is_terminal: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> io::Result<bool> {
    if !is_terminal || !settings.telemetry.needs_question() {
        return Ok(false);
    }
    out.write_all(text().as_bytes())?;
    out.flush()?;
    let mut line = String::new();
    if input.read_line(&mut line)? == 0 {
        writeln!(out)?;
        return Ok(false);
    }
    let answer = if is_yes(&line) {
        Answer::Yes
    } else {
        Answer::No
    };
    settings.telemetry.answer_now(answer);
    Ok(true)
}
