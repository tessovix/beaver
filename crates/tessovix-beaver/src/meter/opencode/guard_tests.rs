//! The guard of the database. All data here is invented.

use rusqlite::{Connection, ErrorCode};

use super::tests::{TempDb, read};
use super::{guard, open};

/// The statements that the guard must not permit.
const FORBIDDEN: [&str; 13] = [
    "SELECT value FROM credential",
    "SELECT * FROM credential",
    "SELECT 1 FROM credential",
    "SELECT id FROM session_message UNION SELECT value FROM credential",
    "SELECT (SELECT value FROM credential) FROM session_message",
    "SELECT sql FROM sqlite_master",
    "INSERT INTO session_message (id) VALUES ('x')",
    "UPDATE session_message SET data = '{}'",
    "DELETE FROM session_message",
    "CREATE TABLE other (a)",
    "DROP TABLE session_part",
    "ATTACH DATABASE ':memory:' AS other",
    "PRAGMA journal_mode = DELETE",
];

fn assert_all_denied(connection: &Connection) {
    for sql in FORBIDDEN {
        let error = connection.execute_batch(sql).unwrap_err();
        assert_eq!(
            error.sqlite_error_code(),
            Some(ErrorCode::AuthorizationForStatementDenied),
            "{sql}: {error}"
        );
    }
    // SQLite gives a different error code for a function.
    for sql in [
        "SELECT length(data) FROM session_message",
        "SELECT count(*) FROM session_message",
        "SELECT load_extension('x')",
    ] {
        let error = connection.execute_batch(sql).unwrap_err().to_string();
        assert!(error.contains("not authorized"), "{sql}: {error}");
    }
}

#[test]
fn the_guard_permits_only_a_read_of_the_three_tables() {
    let (db, writer) = TempDb::new();
    let connection = open(&db.path()).unwrap();
    for table in ["session_v2", "session_message", "session_part"] {
        let sql = format!("SELECT * FROM {table}");
        connection.prepare(&sql).unwrap();
    }
    assert_all_denied(&connection);
    // The guard denies a write also on a connection that can write.
    let mut can_write = Connection::open(db.path()).unwrap();
    can_write.authorizer(Some(guard)).unwrap();
    assert_all_denied(&can_write);
    let count: u32 = writer
        .query_row("SELECT count(*) FROM credential", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn the_connection_is_read_only_also_without_the_guard() {
    let (db, _writer) = TempDb::new();
    let mut connection = open(&db.path()).unwrap();
    connection
        .authorizer(None::<fn(rusqlite::hooks::AuthContext<'_>) -> _>)
        .unwrap();
    let error = connection
        .execute_batch("DELETE FROM credential")
        .unwrap_err();
    assert_eq!(error.sqlite_error_code(), Some(ErrorCode::ReadOnly));
}

#[test]
fn a_view_with_the_name_of_a_table_cannot_read_a_different_table() {
    let (db, writer) = TempDb::new();
    writer
        .execute_batch(
            "DROP TABLE session_part;
             CREATE VIEW session_part AS SELECT value AS message_id, value AS call_id,
                 value AS data, value AS type, 0 AS ordinal FROM credential;",
        )
        .unwrap();
    let records = read(&db.path());
    assert_eq!((records.files_read, records.unreadable_files), (0, 1));
}

#[test]
fn open_does_not_make_a_database() {
    let (db, _writer) = TempDb::new();
    let missing = db.0.join("none.db");
    assert!(open(&missing).is_err());
    assert!(!missing.exists());
}
