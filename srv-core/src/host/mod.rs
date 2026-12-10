//! Everything a host needs: its config, the feeds it publishes, and the videos it serves.
//!
//! The database is the source of truth; feed XML is rendered from it on request
//! ([`feed_store::render`]). Each domain lives in one file with its schema, queries and public
//! API together. To add a domain (comments, whitelists, ...), add a file and append its schema
//! to [`MIGRATIONS`].
use std::path::{Path, PathBuf};

use crate::{Result, db};

pub mod access;
pub mod blob;
pub mod config;
pub mod daemon;
pub mod feed_store;
pub mod image;
pub mod nonce;
#[cfg(feature = "s3")]
pub mod s3;
pub mod sql;
pub mod social;
pub mod transcode;
pub mod upload;
pub mod video;

pub use config::HostConfig;

/// A file the host serves, and its type.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFile {
    pub key: String,
    pub mime: String,
}

/// Order matters (videos reference feeds). Append-only: databases in use have already run
/// the earlier entries, so changes go in a new one.
const MIGRATIONS: &[&str] = &[feed_store::SCHEMA_V1, video::SCHEMA_V1, feed_store::SCHEMA_V2, social::SCHEMA_V1, social::SCHEMA_V2, access::SCHEMA_V1, feed_store::SCHEMA_V3, upload::SCHEMA_V1, social::SCHEMA_V3, nonce::SCHEMA_V1, video::SCHEMA_V2, upload::SCHEMA_V2];

/// The same schema for databases that aren't SQLite, in steps that stand alone, as some can only
/// make one change per transaction. Append-only, like [`MIGRATIONS`]. Rows that depend on others
/// are removed by the code first, as cascades can go past what a transaction is allowed to change.
#[cfg(feature = "postgres")]
pub(crate) const POSTGRES_SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS feeds (
        slug TEXT PRIMARY KEY, owner TEXT NOT NULL, owner_key TEXT NOT NULL, title TEXT NOT NULL, link TEXT NOT NULL,
        description TEXT NOT NULL, image TEXT, created_at BIGINT NOT NULL, image_file TEXT, image_mime TEXT,
        related TEXT NOT NULL DEFAULT '[]', access TEXT NOT NULL DEFAULT 'public'
    )",
    "CREATE INDEX IF NOT EXISTS feeds_by_owner ON feeds (owner)",
    "CREATE TABLE IF NOT EXISTS videos (
        id TEXT PRIMARY KEY, feed TEXT NOT NULL REFERENCES feeds (slug), meta TEXT NOT NULL, file TEXT NOT NULL,
        mime TEXT NOT NULL, size BIGINT NOT NULL, thumbnail TEXT, thumbnail_mime TEXT, created_at BIGINT NOT NULL,
        status TEXT NOT NULL DEFAULT 'ready', status_error TEXT, width BIGINT, height BIGINT, duration_ms BIGINT,
        views BIGINT NOT NULL DEFAULT 0
    )",
    "CREATE INDEX IF NOT EXISTS videos_by_status ON videos (status, created_at)",
    "CREATE INDEX IF NOT EXISTS videos_by_feed ON videos (feed, created_at)",
    "CREATE TABLE IF NOT EXISTS commenters (
        fingerprint TEXT PRIMARY KEY, public_key TEXT NOT NULL, name TEXT NOT NULL, name_at BIGINT NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS comments (
        id TEXT PRIMARY KEY, video TEXT NOT NULL REFERENCES videos (id), author TEXT NOT NULL REFERENCES commenters (fingerprint),
        signed_name TEXT NOT NULL, body TEXT NOT NULL, audience TEXT NOT NULL, created_at BIGINT NOT NULL,
        signature TEXT NOT NULL UNIQUE, parent TEXT REFERENCES comments (id), added_at BIGINT NOT NULL DEFAULT 0
    )",
    "CREATE INDEX IF NOT EXISTS comments_by_video ON comments (video, created_at)",
    "CREATE INDEX IF NOT EXISTS comments_by_parent ON comments (parent)",
    "CREATE TABLE IF NOT EXISTS ratings (
        video TEXT NOT NULL REFERENCES videos (id), rater TEXT NOT NULL, vote BIGINT, rated_at_ms BIGINT NOT NULL,
        audience TEXT NOT NULL, public_key TEXT NOT NULL, signature TEXT NOT NULL, PRIMARY KEY (video, rater)
    )",
    "CREATE TABLE IF NOT EXISTS comment_ratings (
        comment TEXT NOT NULL REFERENCES comments (id), rater TEXT NOT NULL, vote BIGINT, rated_at_ms BIGINT NOT NULL,
        audience TEXT NOT NULL, public_key TEXT NOT NULL, signature TEXT NOT NULL, PRIMARY KEY (comment, rater)
    )",
    "CREATE TABLE IF NOT EXISTS feed_access (
        feed TEXT NOT NULL REFERENCES feeds (slug), kind TEXT NOT NULL, fingerprint TEXT NOT NULL,
        note TEXT NOT NULL DEFAULT '', PRIMARY KEY (feed, kind, fingerprint)
    )",
    "CREATE TABLE IF NOT EXISTS uploads (
        id TEXT PRIMARY KEY, feed TEXT NOT NULL REFERENCES feeds (slug), meta TEXT NOT NULL, size BIGINT NOT NULL,
        part_size BIGINT NOT NULL, part_key TEXT NOT NULL, expires_at BIGINT NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS upload_parts (
        upload TEXT NOT NULL REFERENCES uploads (id), number BIGINT NOT NULL, etag TEXT NOT NULL, PRIMARY KEY (upload, number)
    )",
    "CREATE TABLE IF NOT EXISTS used_nonces (id TEXT PRIMARY KEY, expires_at BIGINT NOT NULL)",
    "ALTER TABLE videos ADD COLUMN IF NOT EXISTS lease_until BIGINT",
    "ALTER TABLE uploads ADD COLUMN IF NOT EXISTS store_id TEXT",
];


/// A host's config plus an open database: what every host operation needs.
///
/// Cheap to open, so the daemon opens one per request. Not `Sync`, like the connection inside.
pub struct Host {
    pub config: HostConfig,
    pub db: sql::Database,
    pub blobs: blob::Blobs,
    data_dir: PathBuf,
}

impl Host {
    /// Opens the host's database. Fine for one operation: something doing many should use a
    /// [`sql::Pool`] if the host has a database elsewhere, as connecting takes time.
    pub fn open(config: HostConfig) -> Result<Self> {
        let data_dir = config.data_dir()?;
        let db = match &config.database_url {
            #[cfg(feature = "postgres")]
            Some(url) => sql::Pool::connect(url, Default::default())?.database()?,
            #[cfg(not(feature = "postgres"))]
            Some(_) => return Err(crate::Error::Invalid("this program was built without support for a database_url".into())),
            None => sql::Database::sqlite(db::open(&data_dir, MIGRATIONS)?),
        };
        let blobs = open_blobs(&config, &data_dir)?;
        Ok(Self { config, db, blobs, data_dir })
    }

    /// Opens the host, with a connection from `pool`.
    #[cfg(feature = "postgres")]
    pub fn open_in(config: HostConfig, pool: &std::sync::Arc<sql::Pool>) -> Result<Self> {
        let data_dir = config.data_dir()?;
        let db = pool.database()?;
        let blobs = open_blobs(&config, &data_dir)?;
        Ok(Self { config, db, blobs, data_dir })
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
        let db = test_database();
        let blobs = blob::Blobs::Local(dir.path().to_path_buf());
        (Self { config, db, blobs, data_dir: dir.path().to_path_buf() }, dir)
    }
}

fn open_blobs(config: &HostConfig, data_dir: &Path) -> Result<blob::Blobs> {
    match &config.s3 {
        #[cfg(feature = "s3")]
        Some(s3) => Ok(blob::Blobs::S3(s3::S3Store::new(s3)?)),
        #[cfg(not(feature = "s3"))]
        Some(_) => Err(crate::Error::Invalid("this program was built without support for S3".into())),
        None => Ok(blob::Blobs::Local(data_dir.to_path_buf())),
    }
}

/// SQLite in memory, or with `SRV_TEST_DATABASE_URL` set, a schema of its own in that database, so
/// every test that opens a host can also check Postgres.
#[cfg(test)]
fn test_database() -> sql::Database {
    #[cfg(feature = "postgres")]
    if let Ok(url) = std::env::var("SRV_TEST_DATABASE_URL") {
        let schema = format!("test_{}", nanoid::nanoid!(16, &"abcdefghijklmnopqrstuvwxyz".chars().collect::<Vec<_>>()));
        let setup = url.clone();
        let create = schema.clone();
        std::thread::spawn(move || {
            let mut client = postgres::Client::connect(&setup, postgres::NoTls).unwrap();
            client.batch_execute(&format!("CREATE SCHEMA {create}")).unwrap();
        })
        .join()
        .unwrap();
        let separator = if url.contains('?') { '&' } else { '?' };
        let url = format!("{url}{separator}options=-csearch_path%3D{schema}");
        return sql::Pool::connect(&url, Default::default()).unwrap().database().unwrap();
    }
    sql::Database::sqlite(db::open_in_memory(MIGRATIONS).unwrap())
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
