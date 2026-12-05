//! The OpenCode database to the data that the meter counts.
//!
//! **WARNING:** The same database holds sign-in tokens. Open it only with [`open`]: it reads
//! only, and it permits only the three session tables.

mod data;

#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod seller_tests;
#[cfg(test)]
mod tests;

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row, Statement};
use serde_json::Value;

use super::collect::{Collector, MAX_LINE_BYTES, Records};
use super::parse::{Body, Entry, Prompt, UNKNOWN, clean_name};

/// File name of the database in the data directory.
pub(super) const DATABASE: &str = "opencode.db";
/// The only tables that the meter can read.
const TABLES: [&str; 3] = ["session_v2", "session_message", "session_part"];
/// The only SQL function that the meter can use. It gives the size of a value.
const FUNCTION: &str = "octet_length";
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

/// Each message in a fixed order. The data comes later, so that a sort holds no content.
const MESSAGES: &str = "\
    SELECT m.id, m.session_id, m.type, m.time_created, \
        s.parent_id, s.fork_session_id, s.directory, s.time_created \
    FROM session_message AS m LEFT JOIN session_v2 AS s ON s.id = m.session_id \
    WHERE m.type IN ('user', 'assistant', 'compaction') \
    ORDER BY m.session_id, m.seq";
/// The data of one message, if it is not too long.
const MESSAGE_DATA: &str = "\
    SELECT CASE WHEN octet_length(data) <= ?2 THEN data END \
    FROM session_message WHERE id = ?1";
/// The tool parts of one message.
const TOOL_PARTS: &str = "\
    SELECT call_id, CASE WHEN octet_length(data) <= ?2 THEN data END \
    FROM session_part WHERE message_id = ?1 AND type = 'tool' ORDER BY ordinal";

/// `$OPENCODE_DB` (a relative path starts in the data directory), else the database in the data
/// directory: `opencode` in `$XDG_DATA_HOME`, else in `.local/share` in the home directory.
pub(super) fn database_path(
    home: Option<PathBuf>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let data = env("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".local").join("share")))
        .map(|base| base.join("opencode"));
    match env("OPENCODE_DB").filter(|v| v != ":memory:") {
        Some(set) if Path::new(&set).has_root() => Some(set.into()),
        Some(set) => data.map(|dir| dir.join(set)),
        None => data.map(|dir| dir.join(DATABASE)),
    }
}

/// Permits a query of the three tables. Denies all else: each other table, each write, attach,
/// pragma, and each other function.
fn guard(context: AuthContext<'_>) -> Authorization {
    match context.action {
        AuthAction::Select => Authorization::Allow,
        AuthAction::Read { table_name, .. } if TABLES.contains(&table_name) => Authorization::Allow,
        AuthAction::Function { function_name } if function_name == FUNCTION => Authorization::Allow,
        _ => Authorization::Deny,
    }
}

/// Opens the database at `path` for reading, with the guard.
fn open(path: &Path) -> rusqlite::Result<Connection> {
    // No URI flag and no create flag.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.authorizer(Some(guard))?;
    Ok(connection)
}

/// Reads each database of `paths`.
///
/// Fails only if no path is a file. Other failures are counted in the records.
pub(super) fn scan(paths: &[PathBuf], mut collector: Collector) -> io::Result<Records> {
    let mut missing = Vec::new();
    for path in paths {
        // An absolute path never starts with `file:`, so SQLite does not read it as a URI.
        let found = std::path::absolute(path).and_then(|path| match path.metadata()?.is_file() {
            true => Ok(path),
            false => Err(io::ErrorKind::NotFound.into()),
        });
        match found {
            // The SQLite error can quote data of the database, so the meter drops it.
            Ok(path) => {
                let read = read(&path, &mut collector).is_ok();
                collector.add_database(read);
            }
            Err(error) => missing.push(error),
        }
    }
    if missing.len() == paths.len()
        && let Some(first) = missing.drain(..).next()
    {
        return Err(first);
    }
    missing.iter().for_each(|_| collector.unreadable_file());
    Ok(collector.finish())
}

/// The columns of one row of [`MESSAGES`].
struct Message {
    id: String,
    session: String,
    kind: String,
    ts_ms: u64,
    cwd: Option<String>,
    subagent: bool,
    /// A fork holds copies of the messages of its parent. They are older than the fork.
    copy: bool,
}

impl Message {
    /// `None`: a column does not have the necessary type.
    fn read(row: &Row<'_>) -> Option<Self> {
        let text = |column| row.get::<_, String>(column).ok();
        let set = |column| !matches!(row.get_ref(column), Ok(ValueRef::Null) | Err(_));
        let time = row.get::<_, i64>(3).ok()?;
        let started = row.get::<_, i64>(7).ok();
        Some(Self {
            id: text(0)?,
            session: text(1)?,
            kind: text(2)?,
            ts_ms: u64::try_from(time).ok()?,
            cwd: text(6),
            subagent: set(4),
            copy: set(5) && started.is_some_and(|start| time < start),
        })
    }

    fn entry(&self, body: Body) -> Entry {
        let session = Some(self.session.as_str()).filter(|s| !s.is_empty());
        Entry {
            ts_ms: self.ts_ms,
            session: session.map_or_else(|| UNKNOWN.to_owned(), |s| clean_name(Some(s))),
            cwd: self.cwd.clone(),
            body,
            items: Vec::new(),
            listing: Vec::new(),
        }
    }
}

/// The JSON of a column. `None`: no value (too long), or not JSON.
fn json(row: &Row<'_>, column: usize) -> Option<Value> {
    let bytes = row.get_ref(column).ok()?.as_bytes().ok()?;
    serde_json::from_slice(bytes).ok()
}

/// Reads the rows one at a time.
fn read(path: &Path, collector: &mut Collector) -> rusqlite::Result<()> {
    let connection = open(path)?;
    // A missing table or column fails here, before a row counts.
    let mut messages = connection.prepare(MESSAGES)?;
    let mut content = connection.prepare(MESSAGE_DATA)?;
    let mut parts = connection.prepare(TOOL_PARTS)?;
    let mut rows = messages.query([])?;
    let mut session = None;
    while let Some(row) = rows.next()? {
        let Some(message) = Message::read(row) else {
            collector.skipped_line();
            continue;
        };
        if session.as_ref() != Some(&message.session) {
            collector.new_session();
            session = Some(message.session.clone());
        }
        if message.copy {
            continue;
        }
        if message.kind == "user" {
            // The meter does not read the data of a prompt.
            if !message.subagent {
                collector.add_entry(message.entry(Body::User {
                    prompt: Some(Prompt(None)),
                    results: Vec::new(),
                }));
            }
            continue;
        }
        add_reply(collector, &message, &mut content, &mut parts)?;
    }
    Ok(())
}

/// Adds the request and the tool calls of an assistant or compaction message.
fn add_reply(
    collector: &mut Collector,
    message: &Message,
    content: &mut Statement<'_>,
    parts: &mut Statement<'_>,
) -> rusqlite::Result<()> {
    let key = (&message.id, MAX_LINE_BYTES as i64);
    let Some(value) = content.query_row(key, |row| Ok(json(row, 0)))? else {
        collector.skipped_line();
        return Ok(());
    };
    let request = data::request(&value, &message.session, message.subagent);
    let assistant = message.kind == "assistant";
    let mut calls = Vec::new();
    if assistant {
        calls = data::inline_calls(&value);
        let mut rows = parts.query(key)?;
        while let Some(row) = rows.next()? {
            let call_id = row.get::<_, String>(0).ok();
            match json(row, 1) {
                Some(part) => calls.extend(data::call(&part, call_id.as_deref())),
                None => collector.skipped_line(),
            }
        }
    }
    // The collector counts a call and a result one time, also if both places hold it.
    let key_of = |call_id: &str| format!("{}\n{call_id}", message.id);
    let tool_uses = calls
        .iter()
        .map(|c| (key_of(&c.id), c.name.clone(), None))
        .collect();
    let results = calls
        .into_iter()
        .filter_map(|c| Some((key_of(&c.id), c.result?)))
        .collect();
    let request = request.map(|r| ((message.id.clone(), String::new()), r));
    collector.add_entry(message.entry(Body::Assistant { request, tool_uses }));
    collector.add_entry(message.entry(Body::User {
        prompt: None,
        results,
    }));
    Ok(())
}
