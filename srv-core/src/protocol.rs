//! Constants that hosts and clients must agree on. Everything here is part of the srv spec,
//! so changing a value is a protocol change.
//!
//! These are the public routes any viewer uses. The authenticated management API lives in
//! [`crate::api`].

/// XML namespace prefix for srv's RSS extensions.
pub const EXTENSION_PREFIX: &str = "srv";
pub const EXTENSION_NAMESPACE_URL: &str = "https://srv-video.org/ns/1.0";

/// Route a host serves each feed on. `{slug}` is the feed's slug.
pub const FEED_ROUTE: &str = "/feeds/{slug}.xml";
/// Route a host streams videos on. `{id}` is the video ID.
pub const STREAM_ROUTE: &str = "/stream/{id}";
/// Route a host serves video thumbnails on. `{id}` is the video ID.
pub const THUMBNAIL_ROUTE: &str = "/thumbnail/{id}";
/// Route a host serves an uploaded feed picture on. `{slug}` is the feed's slug.
pub const FEED_IMAGE_ROUTE: &str = "/feeds/{slug}/image";

/// Largest image (thumbnail, feed picture) a host accepts and a viewer downloads. Shared so
/// a host never accepts an image viewers would then refuse to show.
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;

pub const FEED_MIME: &str = "application/rss+xml";

fn route(base: &str, route: &str, param: &str, value: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), route.replace(param, value))
}

pub fn feed_url(base: &str, slug: &str) -> String {
    route(base, FEED_ROUTE, "{slug}", slug)
}

pub fn stream_url(base: &str, id: &str) -> String {
    route(base, STREAM_ROUTE, "{id}", id)
}

pub fn thumbnail_url(base: &str, id: &str) -> String {
    route(base, THUMBNAIL_ROUTE, "{id}", id)
}

pub fn feed_image_url(base: &str, slug: &str) -> String {
    route(base, FEED_IMAGE_ROUTE, "{slug}", slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_ignore_trailing_slashes() {
        assert_eq!(feed_url("https://a.example/", "cats"), "https://a.example/feeds/cats.xml");
        assert_eq!(stream_url("https://a.example", "x1"), "https://a.example/stream/x1");
        assert_eq!(thumbnail_url("https://a.example//", "x1"), "https://a.example/thumbnail/x1");
        assert_eq!(feed_image_url("https://a.example", "cats"), "https://a.example/feeds/cats/image");
    }
}
