//! Links to one video: `<feed URL>#<guid>`, e.g. `https://host/feeds/cats.xml#a1B2c3`.
//!
//! Creators put these in a video's related list (and viewers share them), so a video can be
//! found again on whichever host serves it. Only links into srv feeds are meaningful: clients
//! fetch the feed and look the guid up in it.
use std::fmt;

use super::FeedError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VideoRef {
    pub feed_url: String,
    pub guid: String,
}

impl VideoRef {
    pub fn new(feed_url: impl Into<String>, guid: impl Into<String>) -> Self {
        Self { feed_url: feed_url.into(), guid: guid.into() }
    }

    /// Parses `<feed URL>#<guid>`. The feed URL must be http(s); the guid must not be empty.
    pub fn parse(link: &str) -> Result<Self, FeedError> {
        let invalid = || FeedError::InvalidField { field: "video link".into(), value: link.to_string().into() };
        let link = link.trim();
        let (feed_url, guid) = link.rsplit_once('#').ok_or_else(invalid)?;
        if !is_web_url(feed_url) || guid.is_empty() || guid.chars().any(char::is_whitespace) {
            return Err(invalid());
        }
        Ok(Self::new(feed_url, guid))
    }
}

impl fmt::Display for VideoRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.feed_url, self.guid)
    }
}

/// An `http://` or `https://` URL with something after the scheme and no spaces.
pub fn is_web_url(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/') && !r.chars().any(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints() {
        let r = VideoRef::parse(" https://host.example/feeds/cats.xml#a1B2c3 ").unwrap();
        assert_eq!(r, VideoRef::new("https://host.example/feeds/cats.xml", "a1B2c3"));
        assert_eq!(r.to_string(), "https://host.example/feeds/cats.xml#a1B2c3");
    }

    #[test]
    fn rejects_non_srv_links() {
        for bad in [
            "https://youtube.com/watch?v=x",
            "ftp://host/feed.xml#a",
            "https://host/feed.xml#",
            "#abc",
            "https://#abc",
            "https://host/feed.xml#a b",
        ] {
            assert!(VideoRef::parse(bad).is_err(), "{bad}");
        }
    }
}
