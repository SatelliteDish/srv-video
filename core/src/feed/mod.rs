//! The srv feed format: RSS 2.0 plus elements in the `srv:` namespace.
//!
//! This module is a pure codec with no filesystem or network access, so hosts, clients and any
//! future backend share one definition of the spec. Each type converts to and from its
//! `rss` representation next to its own definition.
use rss::{Channel, Image, extension::Extension};
use rsa::RsaPublicKey;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};
use thiserror::Error;

use crate::protocol::{EXTENSION_NAMESPACE_URL, EXTENSION_PREFIX};

mod ext;
mod metadata;
mod namespace;
mod post;
mod public_key;
pub mod reference;
mod source;

use ext::Problems;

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

/// Something in a feed that doesn't follow the srv spec.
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
    /// The account behind the feed, if it says. Hosts that have accounts let it moderate comments.
    #[serde(default)]
    pub owner: Option<RsaPublicKey>,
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
    pub fn new(title: String) -> Self {
        Self {
            title,
            owner: None,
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

    /// Reads a feed, leaving out any parts of it that can't be used, so that one mistake doesn't
    /// hide everything else.
    pub fn from_xml(bytes: &[u8]) -> Result<Self, FeedError> {
        Ok(Self::from_xml_with_problems(bytes)?.0)
    }

    /// Like [`from_xml`](Self::from_xml), also saying what's wrong with the feed. This is for
    /// checking hosts: there's nothing wrong with a feed that follows the spec.
    pub fn from_xml_with_problems(bytes: &[u8]) -> Result<(Self, Vec<FeedError>), FeedError> {
        let normalized = namespace::normalize(bytes).map_err(rss::Error::from)?;
        let channel = Channel::read_from(normalized.xml.as_slice())?;
        if !normalized.declared {
            return Err(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX} namespace").into()));
        }
        let mut problems = Problems::new();
        let feed = Self::read(&channel, &mut problems);
        Ok((feed, problems))
    }

    fn read(ch: &Channel, problems: &mut Problems) -> Self {
        let none = ext::Children::new();
        let srv = ext::srv_elements(&ch.extensions).unwrap_or(&none);

        Self {
            title: ch.title.clone(),
            owner: ext::first(srv, OWNER_KEY).and_then(|owner| {
                let key = ext::require(&owner.children, public_key::KEY_VALUE).and_then(public_key::from_extension);
                ext::noted(key, problems)
            }),
            link: ch.link.clone(),
            description: ch.description.clone(),
            image: ch.image.as_ref().map(|img| img.url.clone()),
            videos: ch.items.iter().filter_map(|item| VideoPost::read(item, problems)).collect(),
            related: ext::all(srv, RELATED_KEY).iter().filter_map(|e| ext::noted(ext::required_attr(e, URL_ATTR), problems)).collect(),
            // A mode this doesn't know still means it isn't for everyone.
            access: ext::first(srv, ACCESS_KEY)
                .map_or(Access::Public, |e| ext::noted(access_of(e), problems).unwrap_or(Access::Teaser)),
        }
    }

    pub fn to_xml(self) -> Result<Vec<u8>, FeedError> {
        Ok(Channel::from(self).write_to(Vec::new())?)
    }
}

fn access_of(element: &Extension) -> Result<Access, FeedError> {
    let mode = ext::required_attr(element, MODE_ATTR)?;
    mode.parse().map_err(|_| FeedError::InvalidField { field: ext::qualified(ACCESS_KEY).into(), value: mode.into() })
}

impl From<Feed> for Channel {
    fn from(feed: Feed) -> Self {
        let Feed { title, owner, link, description, videos, image, access, related } = feed;
        let owner = owner.map(|key| ext::parent(OWNER_KEY, [public_key::to_extension(&key)]));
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
                owner
                    .into_iter()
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
            owner: Some(public_key::tests::sample()),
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
        let feed = Feed::new("Empty".into());
        assert_eq!((feed.clone(), 0), read(&String::from_utf8(feed.to_xml().unwrap()).unwrap()));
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

    const NS: &str = EXTENSION_NAMESPACE_URL;

    /// A feed, and how many problems it has.
    fn read(xml: &str) -> (Feed, usize) {
        let (feed, problems) = Feed::from_xml_with_problems(xml.as_bytes()).unwrap();
        (feed, problems.len())
    }

    fn item(inner: &str) -> String {
        format!("<item><title>Plain</title><description>Words</description><guid>g</guid>{inner}</item>")
    }

    fn channel(inner: &str) -> String {
        format!(r#"<rss version="2.0" xmlns:srv="{NS}"><channel><title>t</title><link>l</link><description>d</description>{inner}</channel></rss>"#)
    }

    const META: &str = "<srv:Meta><srv:Title>A clip</srv:Title></srv:Meta>";
    const SOURCES: &str = r#"<srv:sources><srv:source url="https://h/a.mp4" mime="video/mp4"/></srv:sources>"#;

    #[test]
    fn any_prefix_works_wherever_its_declared() {
        let usual = channel(&item(&format!("{META}{SOURCES}")));
        let expected = read(&usual);
        assert_eq!((expected.0.videos.len(), expected.0.videos[0].meta.title.as_str(), expected.1), (1, "A clip", 0));

        let declaration = format!(r#" xmlns:srv="{NS}""#);
        let bare = usual.replace(&declaration, "");
        for xml in [
            usual.replace("srv:", "v:").replace("xmlns:srv", "xmlns:v"),
            bare.replace("<channel>", &format!("<channel{declaration}>")),
            bare.replace("<item>", &format!("<item{declaration}>")),
            bare.replace("<srv:Meta>", &format!("<srv:Meta{declaration}>")).replace("<srv:sources>", &format!("<srv:sources{declaration}>")),
            // As the default namespace, for just those elements.
            bare.replace("<srv:Meta>", &format!(r#"<Meta xmlns="{NS}">"#))
                .replace("<srv:sources>", &format!(r#"<sources xmlns="{NS}">"#))
                .replace("srv:", ""),
            // The usual prefix meaning something else, even something the RSS library knows.
            usual.replace("srv:", "v:").replace("xmlns:srv", r#"xmlns:srv="http://purl.org/dc/elements/1.1/" xmlns:v"#),
        ] {
            assert_eq!(read(&xml), expected, "{xml}");
        }
    }

    #[test]
    fn other_namespaces_arent_taken_for_srv() {
        let other = r#"xmlns:srv="https://elsewhere.example""#;
        let xml = channel(&item(&format!("{META}{SOURCES}"))).replace(&format!(r#"xmlns:srv="{NS}""#), other);
        assert!(matches!(Feed::from_xml(xml.as_bytes()), Err(FeedError::MissingRequiredField(_))));

        let mixed = channel(&item(&format!(
            r#"<srv:Meta {other}><srv:Title>Not this</srv:Title></srv:Meta><srv:Meta><x:Title xmlns:x="https://elsewhere.example">Nor this <b/></x:Title><srv:Title>A clip</srv:Title></srv:Meta>{SOURCES}"#
        )));
        let (feed, problems) = read(&mixed);
        assert_eq!((feed.videos[0].meta.title.as_str(), problems), ("A clip", 0));
    }

    #[test]
    fn escapes_and_cdata_survive() {
        let xml = channel(&item(&format!(
            r#"<srv:Meta><srv:Title>Cats &amp; <![CDATA[<dogs>]]> &#233;</srv:Title></srv:Meta><srv:comments url="https://h/c?a=1&amp;b=2"/>{SOURCES}"#
        )));
        let video = &read(&xml).0.videos[0];
        assert_eq!(video.meta.title, "Cats & <dogs> é");
        assert_eq!(video.comment_url.as_deref(), Some("https://h/c?a=1&b=2"));
    }

    #[test]
    fn one_bad_video_doesnt_hide_the_rest() {
        let good = item(&format!("{META}{SOURCES}"));
        for (bad, expected_problems) in [
            (META.to_string(), 1),
            (format!("{META}<srv:sources></srv:sources>"), 1),
            (format!(r#"{META}<srv:sources><srv:source mime="video/mp4"/></srv:sources>"#), 2),
            // Something other than a video, which feeds can have too.
            (String::new(), 0),
        ] {
            let (feed, problems) = read(&channel(&format!("{}{good}", item(&bad))));
            assert_eq!((feed.videos.len(), problems), (1, expected_problems), "{bad}");
        }
    }

    #[test]
    fn what_a_video_is_missing_is_made_up_for() {
        let video = |inner: &str, expected_problems| {
            let (mut feed, problems) = read(&channel(&item(inner)));
            assert_eq!(problems, expected_problems, "{inner}");
            feed.videos.pop()
        };
        for meta in ["", "<srv:Meta></srv:Meta>"] {
            let post = video(&format!("{meta}{SOURCES}"), 1).unwrap();
            assert_eq!((post.meta.title.as_str(), post.meta.description.as_deref()), ("Plain", Some("Words")));
        }
        let post = video(&format!("{META}<srv:comments/>{SOURCES}"), 1).unwrap();
        assert_eq!((post.comment_url, post.meta.description), (None, None));

        let one_bad = r#"<srv:sources><srv:source url="https://h/x"/><srv:source url="https://h/a" mime="video/mp4"/></srv:sources>"#;
        assert_eq!(video(&format!("{META}{one_bad}"), 1).unwrap().src_set.len(), 1);

        let untitled = channel(&format!("<item>{SOURCES}</item>"));
        assert!(read(&untitled).0.videos.is_empty());
    }

    #[test]
    fn what_a_channel_gets_wrong_is_left_out() {
        for owner in ["<srv:owner/>", "<srv:owner><srv:RSAKeyValue><srv:Modulus>x</srv:Modulus></srv:RSAKeyValue></srv:owner>"] {
            assert_eq!(read(&channel(owner)), (Feed { link: "l".into(), description: "d".into(), ..Feed::new("t".into()) }, 1), "{owner}");
        }
        assert_eq!(read(&channel(r#"<srv:related/><srv:related url="https://a"/>"#)).0.related, ["https://a"]);
    }

    #[test]
    fn unknown_access_modes_are_for_members() {
        for access in [r#"<srv:access mode="secret"/>"#, "<srv:access/>"] {
            let (feed, problems) = read(&channel(access));
            assert_eq!((feed.access, problems), (Access::Teaser, 1), "{access}");
        }
    }
}
