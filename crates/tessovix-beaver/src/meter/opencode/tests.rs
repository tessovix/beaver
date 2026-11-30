//! The rules of the database rows. All data here is invented.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{Value, json};

use super::scan;
use crate::meter::collect::{Collector, ENTRY_CAP, Filter, MAX_LINE_BYTES, Records};
use crate::meter::{LogFormat, summarize};
use crate::price::Prices;

/// The tables of OpenCode, with some of the columns that the meter does not read.
const SCHEMA: &str = "
    CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, fork_session_id TEXT,
        directory TEXT, time_created INTEGER, title TEXT);
    CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
        seq INTEGER, time_created INTEGER, data TEXT, time_updated INTEGER);
    CREATE UNIQUE INDEX message_seq ON session_message (session_id, seq);
    CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT,
        call_id TEXT, data TEXT, PRIMARY KEY (message_id, ordinal));
    CREATE TABLE credential (id TEXT, value TEXT);
    INSERT INTO credential VALUES ('c', 'invented-token');";

pub(super) struct TempDb(pub(super) PathBuf);

impl TempDb {
    /// An empty database with the tables.
    pub(super) fn new() -> (Self, Connection) {
        let name = format!("beaver-opencode-unit-{}", uuid::Uuid::new_v4());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let writer = Connection::open(dir.join("opencode.db")).unwrap();
        writer.execute_batch(SCHEMA).unwrap();
        (Self(dir), writer)
    }

    pub(super) fn path(&self) -> PathBuf {
        self.0.join("opencode.db")
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

pub(super) fn try_read(path: &Path) -> std::io::Result<Records> {
    let collector = Collector::new(Filter::default(), ENTRY_CAP).format(LogFormat::OpenCode);
    scan(&[path.to_owned()], collector)
}

pub(super) fn read(path: &Path) -> Records {
    try_read(path).unwrap()
}

pub(super) fn session(
    db: &Connection,
    id: &str,
    parent: Option<&str>,
    fork: Option<&str>,
    created: i64,
) {
    db.execute(
        "INSERT INTO session_v2 (id, parent_id, fork_session_id, directory, time_created)
         VALUES (?1, ?2, ?3, '/work/alpha', ?4)",
        (id, parent, fork, created),
    )
    .unwrap();
}

pub(super) fn message(db: &Connection, id: &str, session: &str, kind: &str, seq: i64, data: &str) {
    db.execute(
        "INSERT INTO session_message (id, session_id, type, seq, time_created, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (id, session, kind, seq, 1000 + seq, data),
    )
    .unwrap();
}

fn part(db: &Connection, message: &str, ordinal: i64, call: &str, data: &Value) {
    db.execute(
        "INSERT INTO session_part (message_id, session_id, ordinal, type, call_id, data)
         VALUES (?1, 's', ?2, 'tool', ?3, ?4)",
        (message, ordinal, call, data.to_string()),
    )
    .unwrap();
}

fn tool(id: &str, status: &str, text: &str) -> Value {
    json!({"type": "tool", "id": id, "name": "bash", "state": {"status": status,
        "content": [{"type": "text", "text": text}], "error": {"message": "12"}}})
}

fn report(records: &Records) -> Value {
    serde_json::to_value(summarize(records, &Prices::default())).unwrap()
}

#[test]
fn the_output_includes_the_reasoning_and_an_empty_row_is_no_request() {
    let (db, writer) = TempDb::new();
    session(&writer, "s", None, None, 0);
    let full = json!({"model": {"id": "m"}, "cost": 0.5, "tokens":
        {"input": 100, "output": 20, "reasoning": 5, "cache": {"read": 600, "write": 30}}});
    message(&writer, "a", "s", "assistant", 1, &full.to_string());
    let empty = json!({"tokens": {"input": 0, "output": 0, "reasoning": 0}, "cost": 0});
    message(&writer, "b", "s", "assistant", 2, &empty.to_string());
    let cost_only = json!({"tokens": {}, "cost": 0.25});
    message(&writer, "c", "s", "compaction", 3, &cost_only.to_string());
    message(&writer, "d", "s", "compaction", 4, "{\"summary\":\"x\"}");
    message(&writer, "e", "s", "system", 5, &full.to_string());
    let records = read(&db.path());
    let mut seen: Vec<_> = records
        .requests()
        .map(|r| (r.model.as_str(), r.tokens.0, r.recorded_cost, r.ts_ms))
        .collect();
    seen.sort_by_key(|row| row.3);
    assert_eq!(
        seen,
        [
            ("m", [100, 30, 0, 600, 25], Some(0.5), 1001),
            ("unknown", [0; 5], Some(0.25), 1003),
        ]
    );
    assert_eq!((records.files_read, records.skipped_lines), (1, 0));
}

#[test]
fn a_bad_row_or_a_long_row_is_skipped() {
    let (db, writer) = TempDb::new();
    session(&writer, "s", None, None, 0);
    let good = json!({"tokens": {"input": 1}}).to_string();
    // Valid JSON that is 1 byte longer than the limit.
    let padding = " ".repeat(MAX_LINE_BYTES + 1 - good.len());
    message(
        &writer,
        "long",
        "s",
        "assistant",
        1,
        &format!("{good}{padding}"),
    );
    let padding = " ".repeat(MAX_LINE_BYTES - good.len());
    message(
        &writer,
        "limit",
        "s",
        "assistant",
        2,
        &format!("{good}{padding}"),
    );
    message(&writer, "bad", "s", "assistant", 3, "not json");
    message(&writer, "ok", "s", "assistant", 4, &good);
    writer
        .execute_batch(
            "INSERT INTO session_message VALUES ('time', 's', 'assistant', 5, 'x', '{}', 0);
             INSERT INTO session_part VALUES ('ok', 's', 1, 'tool', 'c', 'not json');",
        )
        .unwrap();
    let records = read(&db.path());
    assert_eq!(records.requests().count(), 2);
    assert_eq!(records.skipped_lines, 4);
    assert_eq!(records.unreadable_files, 0);
}

#[test]
fn a_fork_does_not_count_the_copied_messages() {
    let (db, writer) = TempDb::new();
    session(&writer, "parent", None, None, 0);
    session(&writer, "fork", None, Some("parent"), 1003);
    // A session that is no fork counts a message that is older than the session.
    session(&writer, "late", None, None, 5000);
    let data = json!({"tokens": {"input": 1}, "content": [tool("c", "completed", "1234")]});
    let data = data.to_string();
    for (session, prefix) in [("parent", "p"), ("fork", "f"), ("late", "l")] {
        for seq in 1..=2 {
            let id = |kind: &str| format!("{prefix}-{kind}-{seq}");
            message(&writer, &id("a"), session, "assistant", seq * 2, &data);
            message(&writer, &id("u"), session, "user", seq * 2 - 1, "{}");
        }
    }
    let records = read(&db.path());
    // Times 1001 to 1004: the fork keeps 1003 and 1004.
    let mut ids: Vec<_> = records
        .requests()
        .map(|r| (r.session.clone(), r.ts_ms))
        .collect();
    ids.sort();
    let want = [
        ("fork", 1004),
        ("late", 1002),
        ("late", 1004),
        ("parent", 1002),
        ("parent", 1004),
    ];
    assert_eq!(ids, want.map(|(s, t)| (s.to_owned(), t)));
    assert_eq!(records.prompts.get("fork"), Some(&1));
    assert_eq!(records.prompts.get("parent"), Some(&2));
    assert_eq!(records.tool_uses.len(), 5);
}

#[test]
fn a_child_session_is_a_subagent_with_no_prompts() {
    let (db, writer) = TempDb::new();
    session(&writer, "child", Some("s"), None, 0);
    message(&writer, "u", "child", "user", 1, "{}");
    let data = json!({"tokens": {"input": 1}}).to_string();
    message(&writer, "a", "child", "assistant", 2, &data);
    let records = read(&db.path());
    assert!(records.requests().next().unwrap().subagent);
    assert!(records.prompts.is_empty());
}

#[test]
fn a_call_in_both_places_counts_one_time_and_a_running_call_has_no_result() {
    let (db, writer) = TempDb::new();
    session(&writer, "s", None, None, 0);
    let content = json!([
        {"type": "text", "text": "x"},
        tool("both", "completed", "1234"),
        tool("moved", "running", ""),
        tool("failed", "error", "1234567890"),
        tool("open", "streaming", "1234"),
    ]);
    let data = json!({"content": content}).to_string();
    message(&writer, "a", "s", "assistant", 1, &data);
    part(&writer, "a", 1, "both", &tool("both", "completed", "1234"));
    // The result of this call is only in the part.
    part(
        &writer,
        "a",
        2,
        "moved",
        &tool("moved", "completed", "123456"),
    );
    part(
        &writer,
        "a",
        3,
        "part-only",
        &tool("ignored", "completed", "12"),
    );
    // The same call id in a different message is a different call.
    message(&writer, "b", "s", "assistant", 2, &data);
    let records = read(&db.path());
    assert_eq!(records.tool_uses.len(), 9);
    assert_eq!(records.tool_results.len(), 6);
    let report = report(&records);
    assert_eq!(report["tools"][0]["calls"], 9);
    assert_eq!(report["tools"][0]["errors"], 2);
    // 4 + 6 + (10 + 2) + 2 for message a, and 4 + 12 for message b: 40 characters.
    assert_eq!(report["tools"][0]["est_result_tokens"], 10);
}

#[test]
fn failure_loops_follow_the_sequence_and_stop_at_the_end_of_a_session() {
    let (db, writer) = TempDb::new();
    session(&writer, "a", None, None, 0);
    session(&writer, "b", None, None, 0);
    let call = |status: &str| json!({"content": [tool("c", status, "")]}).to_string();
    // In `seq` order: error, error, completed, error, error. No loop. The insert order and the
    // id order would give a loop.
    for (id, seq, status) in [
        ("1", 1, "error"),
        ("2", 2, "error"),
        ("4", 4, "error"),
        ("5", 5, "error"),
        ("3", 3, "completed"),
    ] {
        message(&writer, id, "a", "assistant", seq, &call(status));
    }
    // One failure in the next session does not complete a loop.
    message(&writer, "6", "b", "assistant", 1, &call("error"));
    assert_eq!(report(&read(&db.path()))["failure_loops"], 0);
    message(&writer, "7", "b", "assistant", 2, &call("error"));
    message(&writer, "8", "b", "assistant", 3, &call("error"));
    assert_eq!(report(&read(&db.path()))["failure_loops"], 1);
}

#[test]
fn a_missing_table_or_a_bad_file_is_unreadable_and_a_missing_file_fails() {
    let (db, writer) = TempDb::new();
    writer.execute_batch("DROP TABLE session_part").unwrap();
    let records = read(&db.path());
    assert_eq!((records.files_read, records.unreadable_files), (0, 1));
    let bad = db.0.join("bad.db");
    std::fs::write(
        &bad,
        "this is not a database, and it is long enough".repeat(20),
    )
    .unwrap();
    assert_eq!(read(&bad).unreadable_files, 1);
    assert!(try_read(&db.0.join("none.db")).is_err());
    assert!(try_read(&db.0).is_err());
}
