//! Constants that hosts and clients must agree on. Everything here is part of the srv spec,
//! so changing a value is a protocol change.

/// XML namespace prefix for srv's RSS extensions.
pub const EXTENSION_PREFIX: &str = "srv";
pub const EXTENSION_NAMESPACE_URL: &str = "https://srv-video.org/ns/1.0";

/// Route the host serves its feed on.
pub const FEED_ROUTE: &str = "/feed.xml";
/// Route the host streams videos on. `{id}` is the video ID.
pub const STREAM_ROUTE: &str = "/stream/{id}";

pub const FEED_MIME: &str = "application/rss+xml";
pub const VIDEO_MP4: &str = "video/mp4";

pub fn feed_url(base: &str) -> String {
    format!("{}{FEED_ROUTE}", base.trim_end_matches('/'))
}

pub fn stream_url(base: &str, id: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), STREAM_ROUTE.replace("{id}", id))
}
