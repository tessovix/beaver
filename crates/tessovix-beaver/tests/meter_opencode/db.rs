//! The invented OpenCode database of the test.

use std::path::Path;

use rusqlite::Connection;
use serde_json::{Value, json};

pub const SECRET: &str = "SECRET-MARKER-0c0d";
/// Friday 2026-11-20T10:00:00Z: no DeepSeek peak.
const TIME: i64 = 1_795_168_800_000;
pub const MILLION: u64 = 1_000_000;

fn session(db: &Connection, id: &str, parent: Option<&str>, fork: Option<&str>, after: i64) {
    db.execute(
        "INSERT INTO session_v2 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (
            id,
            parent,
            fork,
            format!("/w/{SECRET}"),
            TIME + after,
            SECRET,
        ),
    )
    .unwrap();
}

fn message(db: &Connection, id: &str, session: &str, kind: &str, after: i64, data: Value) {
    db.execute(
        "INSERT INTO session_message VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (id, session, kind, after, TIME + after, data.to_string()),
    )
    .unwrap();
}

fn reply(model: &str, tokens: Value, cost: f64, content: Value) -> Value {
    // Only the DeepSeek models come from the DeepSeek API.
    let provider = match model.starts_with("deepseek") {
        true => "deepseek",
        false => "p",
    };
    json!({"model": {"id": model, "providerID": provider}, "tokens": tokens, "cost": cost,
        "content": content})
}

fn tool(id: &str, name: &str, status: &str) -> Value {
    json!({"type": "tool", "id": id, "name": name, "input": SECRET, "state": {"status": status,
        "content": [{"type": "text", "text": SECRET}], "error": {"message": SECRET}}})
}

/// A database in WAL mode with a session, a fork, a child session and sign-in data. All rows
/// stay in the WAL file while the connection is open.
pub fn fixture(dir: &Path) -> Connection {
    std::fs::create_dir_all(dir).unwrap();
    let db = Connection::open(dir.join("opencode.db")).unwrap();
    let mode: String = db
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    db.execute_batch(&format!(
        "PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, fork_session_id TEXT,
             directory TEXT, time_created INTEGER, title TEXT);
         CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
             seq INTEGER, time_created INTEGER, data TEXT);
         CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER,
             type TEXT, call_id TEXT, data TEXT, PRIMARY KEY (message_id, ordinal));
         CREATE TABLE account (access_token TEXT);
         CREATE TABLE control_account (access_token TEXT);
         CREATE TABLE credential (value TEXT);
         INSERT INTO account VALUES ('{SECRET}');
         INSERT INTO control_account VALUES ('{SECRET}');
         INSERT INTO credential VALUES ('{SECRET}');"
    ))
    .unwrap();
    let full = json!({"input": MILLION, "output": 400_000, "reasoning": 600_000,
        "cache": {"read": MILLION, "write": MILLION}});
    let first = reply(
        "deepseek-v4-pro",
        full,
        99.0,
        json!([tool("c1", "bash", "completed")]),
    );
    session(&db, "ses_0000aaaa1111", None, None, 0);
    message(
        &db,
        "u1",
        "ses_0000aaaa1111",
        "user",
        1,
        json!({"text": SECRET}),
    );
    message(&db, "a1", "ses_0000aaaa1111", "assistant", 2, first.clone());
    let own = reply("own-model", json!({"input": 10}), 0.25, json!([]));
    message(&db, "a2", "ses_0000aaaa1111", "assistant", 3, own);
    for (ordinal, call, name, status) in
        [(1, "c1", "bash", "completed"), (2, "c2", "edit", "error")]
    {
        db.execute(
            "INSERT INTO session_part VALUES ('a1', 'ses_0000aaaa1111', ?1, 'tool', ?2, ?3)",
            (ordinal, call, tool(call, name, status).to_string()),
        )
        .unwrap();
    }
    // The fork copies the first messages with their old times.
    let fork = "ses_0000bbbb2222";
    session(&db, fork, None, Some("ses_0000aaaa1111"), 10);
    message(&db, "f-u1", fork, "user", 1, json!({"text": SECRET}));
    message(&db, "f-a1", fork, "assistant", 2, first);
    message(&db, "u2", fork, "user", 11, json!({"text": SECRET}));
    let sonnet = reply("claude-sonnet-4", json!({"input": MILLION}), 0.0, json!([]));
    message(&db, "a3", fork, "assistant", 12, sonnet);
    let child = "ses_0000cccc3333";
    session(&db, child, Some("ses_0000aaaa1111"), None, 20);
    message(&db, "u3", child, "user", 21, json!({"text": SECRET}));
    let flash = reply(
        "deepseek-v4-flash",
        json!({"output": MILLION}),
        0.0,
        json!([]),
    );
    message(&db, "a4", child, "assistant", 22, flash);
    db
}
