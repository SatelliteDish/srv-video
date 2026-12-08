//! Everything a viewer needs: fetching feeds and keeping track of the ones they follow.
//!
//! Each domain lives in one file with its schema, queries and public API together. To add a
//! domain (watch history, ratings, ...), add a file and append its schema to [`MIGRATIONS`].
use rusqlite::Connection;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    Result, db,
    dirs::{self, Role},
};

pub mod fetch;
pub mod follow;

pub use fetch::fetch_feed;
pub use follow::{FeedState, FeedSummary, FollowedFeed};

/// Append-only: never edit or reorder a shipped entry, add a new one.
const MIGRATIONS: &[&str] = &[follow::SCHEMA_V1];

pub fn open_db() -> Result<Connection> {
    db::open(&dirs::data_dir(Role::Watch)?, MIGRATIONS)
}

#[cfg(test)]
fn test_db() -> Connection {
    db::open_in_memory(MIGRATIONS).expect("migrations apply to an empty database")
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
