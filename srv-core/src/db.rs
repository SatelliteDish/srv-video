//! SQLite connection handling. Each role keeps its schema next to its queries
//! (`host::db`, `watch::db`) as an ordered list of migrations passed in here.
use rusqlite::Connection;
use std::{path::Path, time::Duration};

use crate::Result;

const DB_FILE: &str = "srv.db";

/// Opens the database in `dir`, applying any migrations it hasn't run yet.
pub fn open(dir: &Path, migrations: &[&str]) -> Result<Connection> {
    let mut conn = Connection::open(dir.join(DB_FILE))?;
    // The daemon and CLI can hold connections at once; wait for locks instead of failing.
    conn.busy_timeout(Duration::from_secs(5))?;
    configure(&conn)?;
    migrate(&mut conn, migrations)?;
    Ok(conn)
}

/// In-memory database with `migrations` applied, for tests.
#[cfg(test)]
pub(crate) fn open_in_memory(migrations: &[&str]) -> Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&mut conn, migrations)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<()> {
    // Off by default in SQLite; schemas rely on ON DELETE CASCADE.
    conn.pragma_update(None, "foreign_keys", true)?;
    Ok(())
}

/// Runs every migration at or after the database's `user_version`, then bumps it.
/// Migrations are append-only: never edit one that has shipped, add a new one.
pub(crate) fn migrate(conn: &mut Connection, migrations: &[&str]) -> Result<()> {
    let applied: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let tx = conn.transaction()?;
    for (i, sql) in migrations.iter().enumerate().skip(applied as usize) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
    }
    tx.commit()?;
    Ok(())
}
