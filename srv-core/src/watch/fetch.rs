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
const MAX_PLAYLIST_BYTES: usize = 64 * 1024;
const MAX_RESOLUTIONS: usize = 16;
const MAX_DIMENSION: u64 = 16_384;

fn http() -> &'static reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| reqwest::Client::builder().timeout(TIMEOUT).build().expect("default TLS backend loads"))
}

/// Fetches and parses the feed at `url`, updating the cache on success. A members-only feed
/// fails with `Unauthorized` (sign in and fetch it with `ApiClient::fetch_feed`).
/// Far more than a feed needs. Hosts aren't trusted, so one can't use up this machine's memory.
const MAX_FEED_BYTES: usize = 16 * 1024 * 1024;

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
    let bytes = read_limited(response.error_for_status()?, MAX_FEED_BYTES).await?;
    let feed = Feed::from_xml(&bytes)?;
    // The cache is an optimisation: failing to write it shouldn't fail the fetch.
    let _ = store(url, &feed);
    Ok(feed)
}

/// Downloads an image a feed links to. Feeds are untrusted, so only http(s) URLs are
/// fetched, and the download stops at [`MAX_IMAGE_BYTES`] rather than trusting the server.
pub async fn fetch_image(url: &str) -> Result<Vec<u8>> {
    fetch_limited(url, MAX_IMAGE_BYTES).await
}

/// The sizes a video's dynamic source offers, largest first, from its multivariant playlist.
pub async fn fetch_resolutions(hls_url: &str) -> Result<Vec<(u64, u64)>> {
    let playlist = fetch_limited(hls_url, MAX_PLAYLIST_BYTES).await?;
    Ok(parse_resolutions(&String::from_utf8_lossy(&playlist)))
}

/// Downloads `url`, which comes from a feed, stopping at `max` bytes.
async fn fetch_limited(url: &str, max: usize) -> Result<Vec<u8>> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(Error::Invalid(format!("not a web URL: {url}")));
    }
    read_limited(http().get(url).send().await?.error_for_status()?, max).await
}

async fn read_limited(mut response: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > max {
            return Err(Error::Invalid(format!("the response is larger than {} KiB", max / 1024)));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The `RESOLUTION`s in a multivariant playlist, largest first, leaving out anything malformed
/// and any repeats. The playlist comes from a feed's host, so there's a limit to how many.
fn parse_resolutions(playlist: &str) -> Vec<(u64, u64)> {
    let parse = |line: &str| {
        let attributes = line.strip_prefix("#EXT-X-STREAM-INF:")?;
        let value = attributes.split(',').find_map(|a| a.trim().strip_prefix("RESOLUTION="))?;
        let (width, height) = value.split_once('x')?;
        let (width, height): (u64, u64) = (width.parse().ok()?, height.parse().ok()?);
        ((1..=MAX_DIMENSION).contains(&width) && (1..=MAX_DIMENSION).contains(&height)).then_some((width, height))
    };
    let mut sizes: Vec<_> = playlist.lines().filter_map(parse).collect();
    sizes.sort_by_key(|(width, height)| std::cmp::Reverse(*width.min(height)));
    sizes.dedup();
    sizes.truncate(MAX_RESOLUTIONS);
    sizes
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

#[cfg(test)]
mod tests {
    use super::parse_resolutions;

    #[test]
    fn reads_resolutions_from_a_playlist() {
        let playlist = "#EXTM3U\n#EXT-X-VERSION:3\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1400000,RESOLUTION=854x480\nhls?d=854x480\n\
            #EXT-X-STREAM-INF:RESOLUTION=1920x1080,BANDWIDTH=5000000\nhls?d=1920x1080\n\
            #EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1280x720\nhls?d=1280x720\n";
        assert_eq!(parse_resolutions(playlist), [(1920, 1080), (1280, 720), (854, 480)]);
    }

    #[test]
    fn portrait_sizes_go_by_their_short_side() {
        let playlist = "#EXT-X-STREAM-INF:RESOLUTION=480x854\n#EXT-X-STREAM-INF:RESOLUTION=720x1280\n";
        assert_eq!(parse_resolutions(playlist), [(720, 1280), (480, 854)]);
    }

    #[test]
    fn ignores_nonsense_from_a_host() {
        let playlist = "<html>\n#EXT-X-STREAM-INF:BANDWIDTH=1\n#EXT-X-STREAM-INF:RESOLUTION=0x720\n\
            #EXT-X-STREAM-INF:RESOLUTION=axb\n#EXT-X-STREAM-INF:RESOLUTION=99999999x720\n\
            #EXT-X-STREAM-INF:RESOLUTION=640x360\n#EXT-X-STREAM-INF:RESOLUTION=640x360\n";
        assert_eq!(parse_resolutions(playlist), [(640, 360)]);
        let many: String = (1..100).map(|n| format!("#EXT-X-STREAM-INF:RESOLUTION={n}x{n}\n")).collect();
        assert_eq!(parse_resolutions(&many).len(), 16);
    }
}
