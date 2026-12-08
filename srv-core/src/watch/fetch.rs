//! Fetching feeds over HTTP, with an on-disk cache of the last good copy of each.
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::OnceLock, time::Duration};

use crate::{
    Error, Result, unix_now,
    dirs::{self, Role},
    feed::Feed,
    protocol::MAX_IMAGE_BYTES,
};

/// Feeds come from anywhere, so a host that hangs mustn't hold anything up for long.
const TIMEOUT: Duration = Duration::from_secs(15);

fn http() -> &'static reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| reqwest::Client::builder().timeout(TIMEOUT).build().expect("default TLS backend loads"))
}

/// Fetches and parses the feed at `url`, updating the cache on success. A members-only feed
/// fails with `Unauthorized` (sign in and fetch it with `ApiClient::fetch_feed`).
pub async fn fetch_feed(url: &str) -> Result<Feed> {
    if !crate::feed::reference::is_web_url(url) {
        return Err(Error::Invalid(format!("not a web URL: {url}")));
    }
    let response = http().get(url).send().await?;
    match response.status().as_u16() {
        401 => return Err(Error::Unauthorized("this feed is for members".into())),
        403 => return Err(Error::Forbidden("this feed isn't available to you".into())),
        _ => {}
    }
    let bytes = response.error_for_status()?.bytes().await?;
    let feed = Feed::from_xml(&bytes)?;
    // The cache is an optimisation: failing to write it shouldn't fail the fetch.
    let _ = store(url, &feed);
    Ok(feed)
}

/// Downloads an image a feed links to. Feeds are untrusted, so only http(s) URLs are
/// fetched, and the download stops at [`MAX_IMAGE_BYTES`] rather than trusting the server.
pub async fn fetch_image(url: &str) -> Result<Vec<u8>> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(Error::Invalid(format!("not a web URL: {url}")));
    }
    let mut response = http().get(url).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > MAX_IMAGE_BYTES {
            return Err(Error::Invalid(format!("image is larger than {} MiB", MAX_IMAGE_BYTES / (1024 * 1024))));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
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
