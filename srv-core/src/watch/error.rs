use thiserror::Error;
use std::borrow::Cow;

use crate::feed::FeedError;

#[derive(Debug, Error)]
pub enum WatchError {
    #[error("Database Error: {0}")]
    DataBaseErr(Cow<'static, str>),
    #[error("Network Error: {0}")]
    NetworkErr(Cow<'static, str>),
    #[error("{0}")]
    FeedErr(#[from]FeedError),
}

