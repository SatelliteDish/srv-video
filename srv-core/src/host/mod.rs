//! Everything a host needs: its config, the feeds it publishes, and the videos it serves.
//!
//! The database is the source of truth; feed XML is rendered from it on request
//! ([`feed_store::render`]). Each domain lives in one file with its schema, queries and public
//! API together. To add a domain (comments, whitelists, ...), add a file and append its schema
//! to [`MIGRATIONS`].
use std::path::{Path, PathBuf};

use crate::{Result, db};

pub mod access;
pub mod config;
pub mod daemon;
pub mod feed_store;
pub mod image;
pub mod sql;
pub mod social;
pub mod transcode;
pub mod upload;
pub mod video;

pub use config::HostConfig;

/// A file the host serves, and its type.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFile {
    pub path: PathBuf,
    pub mime: String,
}

/// Order matters (videos reference feeds). Append-only: databases in use have already run
/// the earlier entries, so changes go in a new one.
const MIGRATIONS: &[&str] = &[feed_store::SCHEMA_V1, video::SCHEMA_V1, feed_store::SCHEMA_V2, social::SCHEMA_V1, social::SCHEMA_V2, access::SCHEMA_V1, feed_store::SCHEMA_V3, upload::SCHEMA_V1];

/// A host's config plus an open database: what every host operation needs.
///
/// Cheap to open, so the daemon opens one per request. Not `Sync`, like the connection inside.
pub struct Host {
    pub config: HostConfig,
    pub db: sql::Database,
    data_dir: PathBuf,
}

impl Host {
    pub fn open(config: HostConfig) -> Result<Self> {
        let data_dir = config.data_dir()?;
        let db = sql::Database::sqlite(db::open(&data_dir, MIGRATIONS)?);
        Ok(Self { config, db, data_dir })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// A host in a temp dir with an in-memory database. Keep the `TempDir` alive.
    #[cfg(test)]
    pub(crate) fn for_test() -> (Self, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let config = HostConfig {
            data_dir: Some(dir.path().to_path_buf()),
            public_url: "https://host.example".into(),
            // Test fixtures are fake videos, which ffmpeg would rightly refuse.
            transcode: config::TranscodeConfig { enabled: false, ..Default::default() },
            ..Default::default()
        };
        let db = sql::Database::sqlite(db::open_in_memory(MIGRATIONS).unwrap());
        (Self { config, db, data_dir: dir.path().to_path_buf() }, dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database made by any earlier build upgrades cleanly to the current schema.
    #[test]
    fn every_earlier_schema_upgrades() {
        for applied in 0..MIGRATIONS.len() {
            let mut conn = db::open_in_memory(&MIGRATIONS[..applied]).unwrap();
            db::migrate(&mut conn, MIGRATIONS).unwrap_or_else(|e| panic!("from version {applied}: {e}"));
            let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(version, MIGRATIONS.len());
        }
    }
}
