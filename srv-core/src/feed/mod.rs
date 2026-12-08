//! The srv feed format: RSS 2.0 plus elements in the `srv:` namespace.
//!
//! This module is a pure codec with no filesystem or network access, so hosts, clients and any
//! future backend share one definition of the spec. Each type converts to and from its
//! `rss` representation next to its own definition.
use rss::{Channel, Image};
use rsa::RsaPublicKey;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};
use thiserror::Error;

use crate::protocol::{EXTENSION_NAMESPACE_URL, EXTENSION_PREFIX};

mod ext;
mod metadata;
mod post;
mod public_key;
mod source;

pub use metadata::VideoMetadata;
pub use post::VideoPost;
pub use source::VideoSource;

const OWNER_KEY: &str = "owner";

/// A feed that doesn't follow the srv spec.
#[derive(Debug, Error)]
pub enum FeedError {
    #[error("Missing required field \"{0}\"")]
    MissingRequiredField(Cow<'static, str>),
    #[error("\"{field}\" had an unexpected value of \"{value}\"")]
    InvalidField {
        field: Cow<'static, str>,
        value: Cow<'static, str>,
    },
    #[error("Feed could not be parsed as RSS: {0}")]
    InvalidFeed(#[from] rss::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Feed {
    pub title: String,
    pub owner: RsaPublicKey,
    pub link: String,
    pub description: String,
    pub videos: Vec<VideoPost>,
    pub image: Option<String>,
}

impl Feed {
    pub fn new(title: String, owner: RsaPublicKey) -> Self {
        Self {
            title,
            owner,
            link: String::new(),
            description: String::new(),
            videos: Vec::new(),
            image: None,
        }
    }

    pub fn from_xml(bytes: &[u8]) -> Result<Self, FeedError> {
        Feed::try_from(&Channel::read_from(bytes)?)
    }

    pub fn to_xml(self) -> Result<Vec<u8>, FeedError> {
        Ok(Channel::from(self).write_to(Vec::new())?)
    }
}

impl TryFrom<&Channel> for Feed {
    type Error = FeedError;

    fn try_from(ch: &Channel) -> Result<Self, Self::Error> {
        let srv = ext::srv_elements(&ch.extensions)?;
        let owner = ext::require(srv, OWNER_KEY)?;

        Ok(Self {
            title: ch.title.clone(),
            owner: public_key::from_extension(ext::require(&owner.children, public_key::KEY_VALUE)?)?,
            link: ch.link.clone(),
            description: ch.description.clone(),
            image: ch.image.as_ref().map(|img| img.url.clone()),
            videos: ch.items.iter().map(VideoPost::try_from).collect::<Result<_, _>>()?,
        })
    }
}

impl From<Feed> for Channel {
    fn from(feed: Feed) -> Self {
        let Feed { title, owner, link, description, videos, image } = feed;
        let owner = ext::parent(OWNER_KEY, [public_key::to_extension(&owner)]);

        Channel {
            image: image.map(|url| Image {
                url,
                title: title.clone(),
                link: link.clone(),
                ..Default::default()
            }),
            title,
            link,
            description,
            namespaces: BTreeMap::from([(
                EXTENSION_PREFIX.to_string(),
                EXTENSION_NAMESPACE_URL.to_string(),
            )]),
            items: videos.into_iter().map(Into::into).collect(),
            extensions: ext::into_extension_map([owner]),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Feed {
        Feed {
            title: "My feed".into(),
            owner: public_key::tests::sample(),
            link: "https://example.com".into(),
            description: "Videos about things".into(),
            videos: vec![post::tests::sample(), post::tests::sample()],
            image: Some("https://example.com/pfp.png".into()),
        }
    }

    /// Goes through real XML, so it also checks every element is namespaced correctly
    /// (the parser drops un-prefixed elements it doesn't know).
    #[test]
    fn round_trips_through_xml() {
        let feed = sample();
        let xml = feed.clone().to_xml().unwrap();
        assert_eq!(feed, Feed::from_xml(&xml).unwrap());
    }

    #[test]
    fn empty_feed_round_trips() {
        let feed = Feed::new("Empty".into(), public_key::tests::sample());
        assert_eq!(feed.clone(), Feed::from_xml(&feed.to_xml().unwrap()).unwrap());
    }

    #[test]
    fn plain_rss_is_rejected() {
        let xml = br#"<rss version="2.0"><channel><title>t</title><link>l</link><description>d</description></channel></rss>"#;
        assert!(matches!(Feed::from_xml(xml), Err(FeedError::MissingRequiredField(_))));
    }

    #[test]
    fn non_rss_is_rejected() {
        assert!(matches!(Feed::from_xml(b"<html></html>"), Err(FeedError::InvalidFeed(_))));
    }
}
