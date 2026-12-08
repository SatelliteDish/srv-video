//! Everything a host needs: its config, the feed it publishes, and the videos it serves.
//!
//! Each domain lives in one file with its schema, queries and public API together. To add a
//! domain (comments, whitelists, ...), add a file and append its schema to [`MIGRATIONS`].
use rusqlite::Connection;

use crate::{Result, db};

pub mod config;
pub mod feed_store;
pub mod video;

pub use config::HostConfig;

/// Append-only: never edit or reorder a shipped entry, add a new one.
const MIGRATIONS: &[&str] = &[video::SCHEMA_V1];

pub fn open_db(config: &HostConfig) -> Result<Connection> {
    db::open(&config.data_dir()?, MIGRATIONS)
}

#[cfg(test)]
fn test_db() -> Connection {
    db::open_in_memory(MIGRATIONS).expect("migrations apply to an empty database")
}
