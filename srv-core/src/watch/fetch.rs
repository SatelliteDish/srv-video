//! Fetching feeds over HTTP, with an on-disk cache of the last good copy of each.
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

use super::unix_now;
use crate::{
    Result,
    dirs::{self, Role},
    feed::Feed,
};

/// Fetches and parses the feed at `url`, updating the cache on success.
pub async fn fetch_feed(url: &str) -> Result<Feed> {
    let bytes = reqwest::get(url).await?.error_for_status()?.bytes().await?;
    let feed = Feed::from_xml(&bytes)?;
    // The cache is an optimisation: failing to write it shouldn't fail the fetch.
    let _ = store(url, &feed);
    Ok(feed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedFeed {
    /// Unix seconds.
    pub fetched_at: u64,
    pub feed: Feed,
}

/// The last successfully fetched copy of `url`, if any.
pub fn cached(url: &str) -> Result<Option<CachedFeed>> {
    let path = cache_path(url)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&fs::read(path)?)?))
}

fn store(url: &str, feed: &Feed) -> Result<()> {
    let cached = CachedFeed { fetched_at: unix_now(), feed: feed.clone() };
    fs::write(cache_path(url)?, serde_json::to_vec(&cached)?)?;
    Ok(())
}

fn cache_path(url: &str) -> Result<PathBuf> {
    let name = format!("{}.json", blake3::hash(url.as_bytes()));
    Ok(dirs::cache_dir(Role::Watch)?.join(name))
}
