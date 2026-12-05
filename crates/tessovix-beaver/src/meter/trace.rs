//! The events of a transcript that the cost breakdown reads. An event holds counts and salted
//! hashes. It never holds content.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hash};
use std::sync::OnceLock;

use serde_json::Value;

use super::parse::{Entry, blocks, is_type, text_chars};

#[cfg(test)]
mod tests;

/// An image costs at most this number of tokens: the model scales a large image down.
const IMAGE_TOKENS_MAX: u64 = 1_600;
/// A document costs at most this number of tokens: 100 pages of 3,000 tokens.
const DOCUMENT_TOKENS_MAX: u64 = 300_000;
const CHARS_PER_TOKEN: u64 = 4;
/// The `compact_boundary` subtype of a `system` line of Claude Code.
pub(super) const COMPACT_BOUNDARY: &str = "compact_boundary";
/// The start of the text of a user line that Claude Code writes when the user stops a request.
const INTERRUPT_MARKER: &str = "[Request interrupted by user";

/// What a tool call does to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Class {
    Read,
    Edit,
    Other,
}

/// The file and the range of a call. Both are hashes with a salt that is new for each run. Beaver
/// never prints or saves them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Target {
    pub(super) file: u64,
    pub(super) range: u64,
}

/// Images and documents of one message or result.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Media {
    pub(super) images: u32,
    pub(super) documents: u32,
    /// Estimated tokens of all of them.
    pub(super) tokens: u64,
}

impl Media {
    pub(super) fn is_empty(&self) -> bool {
        self.images == 0 && self.documents == 0
    }
}

/// One event of a transcript, in the order of the log.
#[derive(Debug)]
pub(super) enum Item {
    /// A user prompt. It can hold images or documents.
    Prompt {
        media: Media,
        /// True: the line is the interrupt marker of Claude Code. Beaver keeps no text.
        interrupt: bool,
        ts_ms: u64,
    },
    /// A line of a request. The key is the one of the collector: a request has more than one line.
    Request((String, String)),
    Call {
        id: String,
        class: Class,
        target: Option<Target>,
        ts_ms: u64,
    },
    Result {
        id: String,
        failed: bool,
        /// Characters of the text. The tokens are an estimate.
        chars: u64,
        media: Media,
    },
    /// The tokens of the prompt before and after the compaction, if the log has them.
    Compaction {
        before: Option<u64>,
        after: Option<u64>,
    },
}

/// The events of each transcript. A trace run builds it.
#[derive(Debug, Default)]
pub(super) struct Trace {
    /// True: the collector keeps events.
    pub(super) enabled: bool,
    /// One list for each log file, which is one transcript.
    pub(super) contexts: Vec<Vec<Item>>,
    /// The session and working directory of each transcript, in the order of `contexts`.
    pub(super) origins: Vec<Origin>,
    items: usize,
}

/// The session and the working directory of the first counted line of a transcript.
#[derive(Debug, Default)]
pub(super) struct Origin {
    pub(super) session: Option<String>,
    pub(super) cwd: Option<String>,
}

impl Trace {
    /// Starts the events of the next transcript.
    pub(super) fn start_context(&mut self) {
        if self.enabled {
            self.contexts.push(Vec::new());
            self.origins.push(Origin::default());
        }
    }

    /// Keeps the session and the working directory of the current transcript, if it has none.
    fn note_origin(&mut self, session: &str, cwd: Option<&str>) {
        let Some(origin) = self.origins.last_mut().filter(|_| self.enabled) else {
            return;
        };
        if origin.session.is_none() {
            origin.session = Some(session.to_owned());
        }
        if origin.cwd.is_none() {
            origin.cwd = cwd.map(str::to_owned);
        }
    }

    /// Moves the events of `entry` to the current transcript, up to `cap` events in all, and keeps
    /// the origin of the transcript. Returns false if some events did not fit.
    pub(super) fn add(&mut self, entry: &mut Entry, cap: usize) -> bool {
        self.note_origin(&entry.session, entry.cwd.as_deref());
        let items = std::mem::take(&mut entry.items);
        let Some(context) = self.contexts.last_mut().filter(|_| self.enabled) else {
            return true;
        };
        let room = cap.saturating_sub(self.items).min(items.len());
        context.extend(items.into_iter().take(room));
        self.items += room;
        self.items < cap
    }
}

/// Estimated tokens of a text of `chars` characters.
pub(super) fn text_tokens(chars: u64) -> u64 {
    chars / CHARS_PER_TOKEN
}

/// A hash of `value` with the salt of this run.
pub(super) fn salted_hash(value: &impl Hash) -> u64 {
    static SALT: OnceLock<RandomState> = OnceLock::new();
    SALT.get_or_init(RandomState::new).hash_one(value)
}

fn class_of(name: &str) -> Class {
    match name {
        "Read" => Class::Read,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => Class::Edit,
        _ => Class::Other,
    }
}

fn target_of(input: &Value) -> Option<Target> {
    let path = ["file_path", "notebook_path"]
        .iter()
        .find_map(|key| input.get(key).and_then(Value::as_str))?;
    let number = |key: &str| input.get(key).and_then(Value::as_u64);
    let pages = input.get("pages").and_then(Value::as_str);
    Some(Target {
        file: salted_hash(&path),
        range: salted_hash(&(path, number("offset"), number("limit"), pages)),
    })
}

/// The tool call blocks of an assistant message of the time `ts_ms`.
pub(super) fn calls(message: &Value, ts_ms: u64) -> impl Iterator<Item = Item> + '_ {
    blocks(message.get("content"))
        .filter(|b| is_type(b, "tool_use"))
        .filter_map(move |b| {
            let class = class_of(b.get("name").and_then(Value::as_str)?);
            Some(Item::Call {
                id: b.get("id")?.as_str()?.to_owned(),
                class,
                target: b
                    .get("input")
                    .and_then(target_of)
                    .filter(|_| class != Class::Other),
                ts_ms,
            })
        })
}

/// True if the text of a user message starts with the interrupt marker of Claude Code.
pub(super) fn is_interrupt(content: Option<&Value>) -> bool {
    let text = match content {
        Some(Value::String(text)) => Some(text.as_str()),
        _ => blocks(content).find_map(|b| b.get("text").and_then(Value::as_str)),
    };
    text.is_some_and(|text| text.starts_with(INTERRUPT_MARKER))
}

/// The images and documents in `list`: a list of content blocks.
pub(super) fn media_of(list: Option<&Value>) -> Media {
    let mut media = Media::default();
    for block in blocks(list) {
        let data_chars = block
            .get("source")
            .and_then(|s| s.get("data"))
            .and_then(Value::as_str)
            .map_or(0, |data| data.len() as u64);
        let (count, cap) = if is_type(block, "image") {
            (&mut media.images, IMAGE_TOKENS_MAX)
        } else if is_type(block, "document") {
            (&mut media.documents, DOCUMENT_TOKENS_MAX)
        } else {
            continue;
        };
        *count = count.saturating_add(1);
        media.tokens = media
            .tokens
            .saturating_add(text_tokens(data_chars).min(cap));
    }
    media
}

/// The tool result blocks of a user message.
pub(super) fn results(content: Option<&Value>) -> impl Iterator<Item = Item> {
    blocks(content)
        .filter(|b| is_type(b, "tool_result"))
        .filter_map(|b| {
            Some(Item::Result {
                id: b.get("tool_use_id")?.as_str()?.to_owned(),
                failed: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                chars: text_chars(b.get("content")),
                media: media_of(b.get("content")),
            })
        })
}

/// The compaction of a `compactMetadata` object.
pub(super) fn compaction(metadata: Option<&Value>) -> Item {
    let tokens = |key: &str| metadata?.get(key)?.as_u64();
    Item::Compaction {
        before: tokens("preTokens"),
        after: tokens("postTokens"),
    }
}
