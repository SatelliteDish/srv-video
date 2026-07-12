use thiserror::Error;
use srv_core::feed::{
    Feed,
};

use super::{
    get_data_dir,
    IoErr,
};

mod video;
pub use video::{
    post_to_feed,
    AddVideoRequest,
    AddVideoRequestBuilder,
};

const FEED_FILE: &str = "feed.xml";

#[derive(Debug, Error)]
pub enum FeedErr {
    #[error("{0}")]
    IoError(#[from]IoErr),
    #[error("{0}")]
    FeedError(#[from]rss::Error),
}


pub async fn save_feed(feed: Feed) -> Result<(), FeedErr> {
    let mut path = get_data_dir()?;
    // TODO add support for multiple feeds
    path.push(FEED_FILE);

    Ok(feed.write_to_path(&path).unwrap())
}
