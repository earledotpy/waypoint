//! Opening the database and bringing its schema up to date.
//!
//! Every connection Waypoint uses is made by `open` (or `open_in_memory` in
//! tests), so every connection gets the same settings and the same schema
//! (architecture doc §2 and §6). Nothing else should call rusqlite's
//! `Connection::open` directly.
//! See docs/learning/concepts/sqlite-migrations.md, closures.md for the
//! `|row| …` closures, and borrowing.md for the `&Path` / `&mut conn` /
//! `mut conn` in the signatures below.

use std::path::Path;

use rusqlite::{Connection, Transaction};
use rusqlite_migration::{HookResult, M, Migrations};
use uuid::Uuid;

use crate::error::DomainError;

/// Every migration, oldest first. Migration N is the Nth entry, and after it
/// runs SQLite's `PRAGMA user_version` is N. Only ever append to this list:
/// editing or reordering an entry that has already run on someone's database
/// would leave their schema different from a fresh one.
///
/// `include_str!` pastes the `.sql` file into the program when it's compiled,
/// so the app never has to find the file on disk at runtime.
fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("../migrations/0001_create_skill_node.sql")),
        M::up(include_str!("../migrations/0002_create_skill_edge.sql")),
        // Migration 3 also backfills one creation event per pre-existing node.
        // `backfill_creation_events` is passed by name (no parentheses), so
        // `rusqlite_migration` calls it right after the SQL runs, inside the
        // same transaction.
        M::up_with_hook(
            include_str!("../migrations/0003_create_node_state_event.sql"),
            backfill_creation_events,
        ),
    ])
}

/// Writes one creation event per node that already existed before migration 3.
///
/// This is Rust rather than SQL because every `id` must be a UUIDv7
/// (ADR 0002), and SQLite has no built-in way to generate one. Because it runs
/// as a `rusqlite_migration` hook inside migration 3's transaction, any
/// failure rolls back both the table creation and the inserts, leaving the
/// database untouched at version 2.
fn backfill_creation_events(tx: &Transaction) -> HookResult {
    let mut select = tx.prepare(
        "SELECT id, state, created_at
         FROM skill_node
         ORDER BY created_at, id",
    )?;
    let existing_nodes: Vec<(String, String, String)> = select
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut insert = tx.prepare(
        "INSERT INTO node_state_event
             (id, node_id, from_state, to_state, actor, cause_ref, reason, at)
         VALUES (?1, ?2, NULL, ?3, 'human', NULL, NULL, ?4)",
    )?;
    for (node_id, state, created_at) in existing_nodes {
        let event_id = Uuid::now_v7().to_string();
        insert.execute((&event_id, &node_id, &state, &created_at))?;
    }
    Ok(())
}

/// Opens (or creates) the database file at `path`, ready to use.
pub fn open(path: &Path) -> Result<Connection, DomainError> {
    let conn = Connection::open(path)?;
    prepare(conn)
}

/// Opens a fresh database that lives only in memory and disappears when the
/// connection is dropped. For tests: same settings, same schema, no file.
pub fn open_in_memory() -> Result<Connection, DomainError> {
    let conn = Connection::open_in_memory()?;
    prepare(conn)
}

/// The settings and migrations every connection gets, whichever way it was
/// opened.
fn prepare(mut conn: Connection) -> Result<Connection, DomainError> {
    // SQLite ignores foreign keys unless each connection turns them on.
    // skill_edge relies on them, and later tables (evidence records) will too.
    // See docs/learning/concepts/foreign-keys.md.
    conn.pragma_update(None, "foreign_keys", "ON")?;
    // Write-ahead logging: readers don't block the writer, so a read (for
    // example, the UI refreshing a list) never waits for a write to finish.
    // An in-memory database has no file to log beside, so SQLite quietly
    // keeps its "memory" mode there.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // Runs every migration newer than the database's `user_version`. It runs
    // before `open` returns, so no command ever sees an old schema.
    migrations().to_latest(&mut conn)?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_version(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    fn table_exists(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    }

    /// Inserts a node with the given id, so an edge has something to point at.
    fn insert_node(conn: &Connection, id: &str) {
        conn.execute(
            "INSERT INTO skill_node (id, title, state, created_at)
             VALUES (?1, 'A skill', 'available', '2026-10-07T10:00:00.000Z')",
            [id],
        )
        .unwrap();
    }

    /// Tries to insert an edge and hands back SQLite's answer, so each test
    /// can check whether the database accepted or refused it.
    fn insert_edge(
        conn: &Connection,
        id: &str,
        from_node_id: &str,
        to_node_id: &str,
        edge_type: &str,
    ) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO skill_edge (id, from_node_id, to_node_id, edge_type)
             VALUES (?1, ?2, ?3, ?4)",
            [id, from_node_id, to_node_id, edge_type],
        )
    }

    // Ids for the schema tests. Real ids are UUIDv7s made by the domain
    // layer; these only need to be different from each other.
    const FOR_LOOP: &str = "0199a1b2-0000-7000-8000-000000000001";
    const FUNCTION: &str = "0199a1b2-0000-7000-8000-000000000002";
    const EDGE_1: &str = "0199a1b2-0000-7000-8000-0000000000e1";
    const EDGE_2: &str = "0199a1b2-0000-7000-8000-0000000000e2";
    const EVENT_1: &str = "0199a1b2-0000-7000-8000-0000000000f1";

    #[test]
    fn open_in_memory_creates_every_table() {
        let conn = open_in_memory().unwrap();

        assert_eq!(user_version(&conn), 3);
        assert!(table_exists(&conn, "skill_node"));
        assert!(table_exists(&conn, "skill_edge"));
        assert!(table_exists(&conn, "node_state_event"));
    }

    #[test]
    fn open_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("waypoint.db");

        let first = open(&path).unwrap();
        assert_eq!(user_version(&first), 3);
        drop(first);

        let second = open(&path).unwrap();
        assert_eq!(user_version(&second), 3);
        assert!(table_exists(&second, "skill_node"));
        assert!(table_exists(&second, "skill_edge"));
        assert!(table_exists(&second, "node_state_event"));
    }

    #[test]
    fn open_turns_on_foreign_keys_and_wal() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("waypoint.db")).unwrap();

        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        let journal_mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(foreign_keys, 1);
        assert_eq!(journal_mode, "wal");
    }

    #[test]
    fn migrations_are_valid() {
        migrations().validate().unwrap();
    }

    #[test]
    fn skill_node_rejects_unknown_state() {
        let conn = open_in_memory().unwrap();

        let result = conn.execute(
            "INSERT INTO skill_node (id, title, state, created_at)
             VALUES ('0199a1b2-0000-7000-8000-000000000001', 'Solve linear equations',
                     'stale', '2026-09-23T10:00:00.000Z')",
            [],
        );

        let error = result.unwrap_err();
        assert!(
            error.to_string().contains("CHECK constraint failed"),
            "expected a CHECK failure, got: {error}"
        );
    }

    #[test]
    fn skill_edge_rejects_an_unknown_node() {
        let conn = open_in_memory().unwrap();
        insert_node(&conn, FUNCTION);

        // FOR_LOOP was never inserted, so no node has that id.
        let result = insert_edge(&conn, EDGE_1, FOR_LOOP, FUNCTION, "hard_prerequisite");

        let error = result.unwrap_err();
        assert!(
            error.to_string().contains("FOREIGN KEY constraint failed"),
            "expected a foreign key failure, got: {error}"
        );
    }

    #[test]
    fn skill_edge_rejects_a_duplicate() {
        let conn = open_in_memory().unwrap();
        insert_node(&conn, FOR_LOOP);
        insert_node(&conn, FUNCTION);
        insert_edge(&conn, EDGE_1, FOR_LOOP, FUNCTION, "hard_prerequisite").unwrap();

        // Same from, to and type as EDGE_1, under a new id.
        let result = insert_edge(&conn, EDGE_2, FOR_LOOP, FUNCTION, "hard_prerequisite");

        let error = result.unwrap_err();
        assert!(
            error.to_string().contains("UNIQUE constraint failed"),
            "expected a UNIQUE failure, got: {error}"
        );
    }

    #[test]
    fn skill_edge_allows_a_prerequisite_and_a_recommendation_between_the_same_nodes() {
        let conn = open_in_memory().unwrap();
        insert_node(&conn, FOR_LOOP);
        insert_node(&conn, FUNCTION);

        insert_edge(&conn, EDGE_1, FOR_LOOP, FUNCTION, "hard_prerequisite").unwrap();
        insert_edge(&conn, EDGE_2, FOR_LOOP, FUNCTION, "soft_recommendation").unwrap();
    }

    #[test]
    fn skill_edge_rejects_a_self_edge() {
        let conn = open_in_memory().unwrap();
        insert_node(&conn, FOR_LOOP);

        let result = insert_edge(&conn, EDGE_1, FOR_LOOP, FOR_LOOP, "hard_prerequisite");

        let error = result.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("CHECK constraint failed: from_node_id <> to_node_id"),
            "expected the self-edge CHECK to fail, got: {error}"
        );
    }

    #[test]
    fn skill_edge_rejects_unknown_edge_type() {
        let conn = open_in_memory().unwrap();
        insert_node(&conn, FOR_LOOP);
        insert_node(&conn, FUNCTION);

        let result = insert_edge(&conn, EDGE_1, FOR_LOOP, FUNCTION, "dependency");

        let error = result.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("CHECK constraint failed: edge_type"),
            "expected the edge_type CHECK to fail, got: {error}"
        );
    }

    #[test]
    fn backfill_writes_one_creation_event_per_existing_node() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        // Stop at version 2 to mimic a database that already had nodes before
        // `node_state_event` existed.
        migrations().to_version(&mut conn, 2).unwrap();

        let first_at = "2026-09-23T10:00:00.000Z";
        let second_at = "2026-09-24T15:30:00.000Z";
        conn.execute(
            "INSERT INTO skill_node (id, title, state, created_at)
             VALUES (?1, 'Write a for loop', 'available', ?2)",
            [FOR_LOOP, first_at],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO skill_node (id, title, state, created_at)
             VALUES (?1, 'Write a function', 'in_progress', ?2)",
            [FUNCTION, second_at],
        )
        .unwrap();

        migrations().to_latest(&mut conn).unwrap();

        struct BackfilledEvent {
            id: String,
            node_id: String,
            from_state: Option<String>,
            to_state: String,
            actor: String,
            cause_ref: Option<String>,
            reason: Option<String>,
            at: String,
        }
        let mut stmt = conn
            .prepare(
                "SELECT id, node_id, from_state, to_state, actor, cause_ref, reason, at
                 FROM node_state_event
                 ORDER BY at, node_id",
            )
            .unwrap();
        let events = stmt
            .query_map([], |row| {
                Ok(BackfilledEvent {
                    id: row.get(0)?,
                    node_id: row.get(1)?,
                    from_state: row.get(2)?,
                    to_state: row.get(3)?,
                    actor: row.get(4)?,
                    cause_ref: row.get(5)?,
                    reason: row.get(6)?,
                    at: row.get(7)?,
                })
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();

        assert_eq!(events.len(), 2);

        assert_eq!(
            events[0].id.len(),
            36,
            "expected a UUIDv7, got {:?}",
            events[0].id
        );
        assert_eq!(events[0].node_id, FOR_LOOP);
        assert_eq!(events[0].from_state, None);
        assert_eq!(events[0].to_state, "available");
        assert_eq!(events[0].actor, "human");
        assert_eq!(events[0].cause_ref, None);
        assert_eq!(events[0].reason, None);
        assert_eq!(events[0].at, first_at);

        assert_eq!(
            events[1].id.len(),
            36,
            "expected a UUIDv7, got {:?}",
            events[1].id
        );
        assert_ne!(events[0].id, events[1].id);
        assert_eq!(events[1].node_id, FUNCTION);
        assert_eq!(events[1].from_state, None);
        assert_eq!(events[1].to_state, "in_progress");
        assert_eq!(events[1].actor, "human");
        assert_eq!(events[1].cause_ref, None);
        assert_eq!(events[1].reason, None);
        assert_eq!(events[1].at, second_at);
    }

    #[test]
    fn backfill_on_an_empty_database_writes_nothing() {
        let conn = open_in_memory().unwrap();

        let count: i64 = conn
            .query_row("SELECT count(*) FROM node_state_event", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn node_state_event_rejects_unknown_actor() {
        let conn = open_in_memory().unwrap();
        insert_node(&conn, FOR_LOOP);

        let result = conn.execute(
            "INSERT INTO node_state_event (id, node_id, from_state, to_state, actor, at)
             VALUES (?1, ?2, NULL, 'available', 'ai', '2026-10-07T10:00:00.000Z')",
            [EVENT_1, FOR_LOOP],
        );

        let error = result.unwrap_err();
        assert!(
            error.to_string().contains("CHECK constraint failed: actor"),
            "expected the actor CHECK to fail, got: {error}"
        );
    }

    #[test]
    fn node_state_event_allows_null_from_state() {
        let conn = open_in_memory().unwrap();
        insert_node(&conn, FOR_LOOP);

        conn.execute(
            "INSERT INTO node_state_event (id, node_id, from_state, to_state, actor, at)
             VALUES (?1, ?2, NULL, 'available', 'human', '2026-10-07T10:00:00.000Z')",
            [EVENT_1, FOR_LOOP],
        )
        .unwrap();
    }
}
