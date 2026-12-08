use std::io;
use thiserror::Error;

use crate::feed::FeedError;

/// The error type for everything in srv-core except feed parsing, which has its own
/// [`FeedError`] because it describes violations of the public spec.
#[derive(Debug, Error)]
pub enum Error {
    #[error("Could not determine the home directory")]
    NoHomeDir,
    #[error("Not found: {0}")]
    NotFound(String),
    /// Something with the same id already exists.
    #[error("Already exists: {0}")]
    Conflict(String),
    /// Input that breaks a rule: a bad slug, an unsupported file type, a file too large...
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Key error: {0}")]
    Key(#[from] rsa::Error),
    #[error(transparent)]
    Feed(#[from] FeedError),
    #[cfg(feature = "watch")]
    #[error("Network error: {0}")]
    Http(#[from] reqwest::Error),
    #[cfg(feature = "host")]
    #[error("Config error: {0}")]
    Config(Box<figment::Error>),
}

#[cfg(feature = "host")]
impl From<figment::Error> for Error {
    fn from(value: figment::Error) -> Self {
        Self::Config(Box::new(value))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
