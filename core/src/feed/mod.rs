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
pub mod reference;
mod source;

pub use metadata::VideoMetadata;
pub use post::VideoPost;
pub use reference::VideoRef;
pub use source::{Quality, VideoSource, find_quality, qualities};

const OWNER_KEY: &str = "owner";
const ACCESS_KEY: &str = "access";
const RELATED_KEY: &str = "related";
const URL_ATTR: &str = "url";
const MODE_ATTR: &str = "mode";

/// Who can see a feed and its videos. Hosts enforce it; it's published (as
/// `<srv:access mode="…"/>`, absent when public) so clients know when to sign in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Anyone can watch. Blocked accounts can't comment or rate.
    #[default]
    Public,
    /// Only listed accounts can see anything, the feed included.
    Private,
    /// The feed (titles, descriptions, thumbnails) is public; videos and interactions are for
    /// listed accounts.
    Teaser,
}

impl Access {
    pub const fn as_str(self) -> &'static str {
        match self {
            Access::Public => "public",
            Access::Private => "private",
            Access::Teaser => "teaser",
        }
    }

    /// Whether watching needs a listed account.
    pub const fn members_only(self) -> bool {
        !matches!(self, Access::Public)
    }
}

impl std::str::FromStr for Access {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "public" => Ok(Access::Public),
            "private" => Ok(Access::Private),
            "teaser" => Ok(Access::Teaser),
            other => Err(format!("\"{other}\" isn't an access mode: use public, private or teaser")),
        }
    }
}

impl std::fmt::Display for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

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
    #[serde(default)]
    pub access: Access,
    /// Other srv feeds the creator recommends, by feed URL. Viewers' recommendations follow
    /// these links.
    #[serde(default)]
    pub related: Vec<String>,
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
            access: Access::Public,
            related: Vec::new(),
        }
    }

    /// The video a [`VideoRef`] into this feed points at.
    pub fn video(&self, guid: &str) -> Option<&VideoPost> {
        self.videos.iter().find(|video| video.guid.as_deref() == Some(guid))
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
            related: ext::all(srv, RELATED_KEY).iter().map(|e| ext::required_attr(e, URL_ATTR)).collect::<Result<_, _>>()?,
            access: match ext::first(srv, ACCESS_KEY) {
                None => Access::Public,
                Some(e) => {
                    let mode = ext::required_attr(e, MODE_ATTR)?;
                    mode.parse().map_err(|_| FeedError::InvalidField { field: ext::qualified(ACCESS_KEY).into(), value: mode.into() })?
                }
            },
        })
    }
}

impl From<Feed> for Channel {
    fn from(feed: Feed) -> Self {
        let Feed { title, owner, link, description, videos, image, access, related } = feed;
        let owner = ext::parent(OWNER_KEY, [public_key::to_extension(&owner)]);
        let access = access.members_only().then(|| ext::with_attrs(ACCESS_KEY, [(MODE_ATTR, access.as_str())]));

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
            extensions: ext::into_extension_map(
                std::iter::once(owner)
                    .chain(access)
                    .chain(related.into_iter().map(|url| ext::with_attrs(RELATED_KEY, [(URL_ATTR, url)]))),
            ),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_videos_by_guid() {
        let mut feed = sample();
        feed.videos[0].guid = Some("a".into());
        feed.videos[1].guid = Some("b".into());
        assert_eq!(feed.video("b"), Some(&feed.videos[1]));
        assert_eq!(feed.video("c"), None);
    }

    #[test]
    fn empty_fields_dont_break_a_feed() {
        let mut feed = sample();
        let meta = &mut feed.videos[0].meta;
        meta.description = Some(String::new());
        meta.thumbnail = Some(String::new());
        meta.tags = vec![String::new(), "kept".into()];
        meta.related = vec![String::new()];
        meta.references = std::collections::HashMap::from([("Sources".to_string(), vec![String::new()])]);

        let parsed = Feed::from_xml(&feed.clone().to_xml().unwrap()).unwrap();
        let meta = &parsed.videos[0].meta;
        assert_eq!((meta.description.as_deref(), meta.thumbnail.as_deref()), (None, None));
        assert_eq!(meta.tags, ["kept"]);
        assert!(meta.related.is_empty() && meta.references.is_empty());
    }

    /// As another host, or an older version of this one, might have written it.
    #[test]
    fn reads_feeds_that_contain_empty_fields() {
        let xml = String::from_utf8(sample().to_xml().unwrap()).unwrap();
        let mut hollow = xml.clone();
        for element in ["Description", "Thumbnail", "Tag", "Related", "Reference"] {
            let open = format!("<srv:{element}");
            let close = format!("</srv:{element}>");
            let mut out = String::new();
            let mut rest = hollow.as_str();
            while let Some(start) = rest.find(&open) {
                let tag_end = start + rest[start..].find('>').unwrap() + 1;
                let end = tag_end + rest[tag_end..].find(&close).unwrap();
                out.push_str(&rest[..tag_end]);
                rest = &rest[end..];
                out.push_str(&rest[..close.len()]);
                rest = &rest[close.len()..];
            }
            out.push_str(rest);
            hollow = out;
        }
        assert_ne!(xml, hollow);
        let parsed = Feed::from_xml(hollow.as_bytes()).unwrap();
        let meta = &parsed.videos[0].meta;
        assert_eq!(meta.description, None);
        assert!(meta.tags.is_empty() && meta.related.is_empty() && meta.references.is_empty());
    }

    fn sample() -> Feed {
        Feed {
            title: "My feed".into(),
            owner: public_key::tests::sample(),
            link: "https://example.com".into(),
            description: "Videos about things".into(),
            videos: vec![post::tests::sample(), post::tests::sample()],
            image: Some("https://example.com/pfp.png".into()),
            access: Access::Teaser,
            related: vec!["https://a.example/feeds/x.xml".into(), "https://b.example/feeds/y.xml".into()],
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
