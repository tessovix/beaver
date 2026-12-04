//! Script class of the user text of a request. Only the class and a character count leave this
//! module: it keeps no text. One pass, no copy, and a cap on the characters that it scans.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A request scans at most this number of characters.
pub const SCAN_CAP: usize = 4096;
/// One script must have this share of the letters (percent) to name the class. Else: `Mixed`.
const DOMINANT_PERCENT: u64 = 80;
/// A text is Vietnamese when this share of its Latin letters (percent) is only Vietnamese.
const VIETNAMESE_PERCENT: u64 = 5;

/// The script of a text. The set is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Script {
    /// Latin letters with no Vietnamese marks, such as English.
    Latin,
    /// Latin letters with the marks of Vietnamese.
    Vietnamese,
    /// Chinese, Japanese, or Korean letters.
    Cjk,
    /// Cyrillic letters.
    Cyrillic,
    /// Arabic letters.
    Arabic,
    /// Devanagari letters.
    Devanagari,
    /// Letters of another script.
    Other,
    /// No script has most of the letters.
    Mixed,
}

#[derive(Clone, Copy)]
enum Kind {
    Latin,
    Cjk,
    Cyrillic,
    Arabic,
    Devanagari,
    Other,
}

const KINDS: usize = 6;

/// The kind of a letter.
fn kind_of(c: char) -> Kind {
    match u32::from(c) {
        0x0000..=0x024F | 0x1E00..=0x1EFF => Kind::Latin,
        0x0400..=0x052F => Kind::Cyrillic,
        0x0600..=0x06FF | 0x0750..=0x077F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Kind::Arabic,
        0x0900..=0x097F => Kind::Devanagari,
        0x1100..=0x11FF
        | 0x3040..=0x30FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF
        | 0x20000..=0x2FA1F => Kind::Cjk,
        _ => Kind::Other,
    }
}

/// True for a letter that only Vietnamese uses (with the Latin Extended Additional block).
fn is_vietnamese_mark(c: char) -> bool {
    matches!(u32::from(c), 0x1EA0..=0x1EF9) || "ăĂơƠưƯđĐ".contains(c)
}

/// Counts the letters of the text that it sees. It keeps counts only.
#[derive(Default)]
pub struct Scan {
    chars: usize,
    letters: [u64; KINDS],
    vietnamese: u64,
}

impl Scan {
    /// True when the cap is reached: no more text counts.
    pub fn is_full(&self) -> bool {
        self.chars >= SCAN_CAP
    }

    /// Adds the first characters of `text`, up to the cap.
    pub fn push(&mut self, text: &str) {
        for c in text.chars().take(SCAN_CAP - self.chars.min(SCAN_CAP)) {
            self.chars += 1;
            if !c.is_alphabetic() {
                continue;
            }
            self.letters[kind_of(c) as usize] += 1;
            self.vietnamese += u64::from(is_vietnamese_mark(c));
        }
    }

    /// The class and the number of scanned characters. `None` if there was no text.
    pub fn finish(&self) -> Option<(Script, u64)> {
        if self.chars == 0 {
            return None;
        }
        Some((self.class(), self.chars as u64))
    }

    fn class(&self) -> Script {
        let total: u64 = self.letters.iter().sum();
        let top = (0..KINDS).max_by_key(|&i| self.letters[i]).unwrap_or(0);
        if total == 0 {
            return Script::Other;
        }
        if self.letters[top] * 100 < total * DOMINANT_PERCENT {
            return Script::Mixed;
        }
        match top {
            0 if self.vietnamese * 100 >= self.letters[0] * VIETNAMESE_PERCENT => {
                Script::Vietnamese
            }
            0 => Script::Latin,
            1 => Script::Cjk,
            2 => Script::Cyrillic,
            3 => Script::Arabic,
            4 => Script::Devanagari,
            _ => Script::Other,
        }
    }
}

/// Adds the text of a message content: a string, or the `text` of each block.
fn push_content(scan: &mut Scan, content: &Value) {
    match content {
        Value::String(text) => scan.push(text),
        Value::Array(blocks) => {
            for text in blocks.iter().filter_map(|b| b.get("text")?.as_str()) {
                scan.push(text);
            }
        }
        _ => {}
    }
}

/// Class of the newest user text in `messages`: a string (one user turn), or the items of a
/// request. The walk starts at the newest item and stops at the cap. Tool results have no text.
pub fn of_messages(messages: &Value) -> Option<(Script, u64)> {
    let mut scan = Scan::default();
    match messages {
        Value::String(text) => scan.push(text),
        Value::Array(items) => {
            for item in items.iter().rev() {
                if scan.is_full() {
                    break;
                }
                if item.get("role").and_then(Value::as_str) == Some("user") {
                    push_content(&mut scan, item.get("content").unwrap_or(&Value::Null));
                }
            }
        }
        _ => {}
    }
    scan.finish()
}
