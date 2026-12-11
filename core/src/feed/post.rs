use chrono::DateTime;
use rss::{Guid, Item};
use serde::{Deserialize, Serialize};

use super::{
    FeedError, VideoMetadata, VideoRef, VideoSource,
    ext::{self, Problems},
    metadata::METADATA_KEY,
    source::SOURCE_KEY,
};

const COMMENTS_KEY: &str = "comments";
const RATINGS_KEY: &str = "ratings";
const VIEWS_KEY: &str = "views";
const SOURCES_KEY: &str = "sources";
const URL_ATTR: &str = "url";

/// One video in a feed. Serialized as an RSS `<item>` carrying srv extensions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoPost {
    /// Stable id for this post within its feed, as RSS `<guid isPermaLink="false">`. Hosts set
    /// it to the video id; clients use it to tell posts apart.
    pub guid: Option<String>,
    pub meta: VideoMetadata,
    /// When it was uploaded, in seconds since the Unix epoch, as RSS `<pubDate>`. Feeds from before
    /// hosts wrote this don't have it.
    #[serde(default)]
    pub published: Option<u64>,
    /// Where viewers read and post comments (see `api::social`).
    pub comment_url: Option<String>,
    /// Where viewers read and set likes/dislikes.
    pub rating_url: Option<String>,
    /// Where viewers read and add to the view count.
    pub views_url: Option<String>,
    pub src_set: Vec<VideoSource>,
}

impl VideoPost {
    /// The link to this post, in a feed at `feed_url`. A post needs a usable guid to have one,
    /// which hosts always give it; other feeds might not.
    pub fn link(&self, feed_url: &str) -> Option<VideoRef> {
        let link = VideoRef::new(feed_url, self.guid.as_deref()?);
        VideoRef::parse(&link.to_string()).ok()
    }
}

impl From<VideoPost> for Item {
    fn from(post: VideoPost) -> Self {
        let VideoPost { guid, meta, published, comment_url, rating_url, views_url, src_set } = post;
        let (title, description) = (meta.title.clone(), meta.description.clone().filter(|d| !d.is_empty()));

        let srv = std::iter::once(meta.into())
            .chain(comment_url.map(|url| ext::with_attrs(COMMENTS_KEY, [(URL_ATTR, url)])))
            .chain(rating_url.map(|url| ext::with_attrs(RATINGS_KEY, [(URL_ATTR, url)])))
            .chain(views_url.map(|url| ext::with_attrs(VIEWS_KEY, [(URL_ATTR, url)])))
            .chain([ext::parent(SOURCES_KEY, src_set.into_iter().map(Into::into))]);

        Item {
            guid: guid.map(|value| Guid { value, permalink: false }),
            title: Some(title),
            description,
            pub_date: published.and_then(|at| DateTime::from_timestamp(at.try_into().ok()?, 0)).map(|at| at.to_rfc2822()),
            extensions: ext::into_extension_map(srv),
            ..Default::default()
        }
    }
}

impl VideoPost {
    /// Reads what it can, or gives nothing if there's no video to show or nothing to call it. An
    /// item with no srv elements is something else, such as a blog post, and isn't a problem.
    pub(super) fn read(item: &Item, problems: &mut Problems) -> Option<Self> {
        let srv = ext::srv_elements(&item.extensions)?;

        let sources = ext::noted(ext::require(srv, SOURCES_KEY), problems)?;
        let src_set: Vec<_> = ext::all(&sources.children, SOURCE_KEY)
            .iter()
            .filter_map(|source| {
                let source = VideoSource::read(source, problems);
                ext::noted(source, problems)
            })
            .collect();
        if src_set.is_empty() {
            problems.push(FeedError::MissingRequiredField(ext::qualified(SOURCE_KEY).into()));
            return None;
        }

        let mut meta = ext::noted(ext::require(srv, METADATA_KEY), problems)
            .map(|meta| VideoMetadata::read(meta, problems))
            .unwrap_or_default();
        if meta.title.is_empty() {
            meta.title = item.title.clone().filter(|title| !title.is_empty())?;
            meta.description = meta.description.or_else(|| item.description.clone().filter(|d| !d.is_empty()));
        }

        let mut url_of = |key| ext::first(srv, key).and_then(|e| ext::noted(ext::required_attr(e, URL_ATTR), problems));
        Some(VideoPost {
            guid: item.guid.as_ref().map(|g| g.value.clone()),
            meta,
            // Nothing depends on it, so one that can't be read isn't worth mentioning.
            published: item.pub_date.as_deref().and_then(|at| DateTime::parse_from_rfc2822(at.trim()).ok()?.timestamp().try_into().ok()),
            comment_url: url_of(COMMENTS_KEY),
            rating_url: url_of(RATINGS_KEY),
            views_url: url_of(VIEWS_KEY),
            src_set,
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::feed::{metadata, source};

    pub fn sample() -> VideoPost {
        VideoPost {
            guid: Some("abc".into()),
            meta: metadata::tests::sample(),
            published: Some(1_700_000_000),
            comment_url: Some("https://example.com/comments/abc".into()),
            rating_url: Some("https://example.com/ratings/abc".into()),
            views_url: Some("https://example.com/views/abc".into()),
            src_set: vec![source::tests::sample()],
        }
    }

    #[test]
    fn round_trips() {
        let bare = VideoPost { guid: None, published: None, comment_url: None, rating_url: None, views_url: None, ..sample() };
        for post in [sample(), bare] {
            let item: Item = post.clone().into();
            let mut problems = Problems::new();
            assert_eq!(Some(post), VideoPost::read(&item, &mut problems));
            assert!(problems.is_empty());
        }
    }

    #[test]
    fn dates_are_standard_rss_and_never_fail_a_feed() {
        let mut item: Item = sample().into();
        assert_eq!(item.pub_date.as_deref(), Some("Tue, 14 Nov 2023 22:13:20 +0000"));
        for (date, expected) in [
            (Some("Tue, 14 Nov 2023 22:13:20 GMT"), Some(1_700_000_000)),
            (Some("Wed, 15 Nov 2023 00:13:20 +0200"), Some(1_700_000_000)),
            (Some("last Tuesday"), None),
            (Some("Mon, 01 Jan 1900 00:00:00 GMT"), None),
            (Some(""), None),
            (None, None),
        ] {
            item.pub_date = date.map(Into::into);
            assert_eq!(VideoPost::read(&item, &mut Problems::new()).unwrap().published, expected, "{date:?}");
        }
    }

    #[test]
    fn links_need_a_usable_guid() {
        let mut post = sample();
        post.guid = Some("a1B2c3".into());
        assert_eq!(post.link("https://host/feeds/cats.xml").unwrap().to_string(), "https://host/feeds/cats.xml#a1B2c3");
        for guid in [None, Some(""), Some("has space")] {
            post.guid = guid.map(Into::into);
            assert_eq!(post.link("https://host/feeds/cats.xml"), None, "{guid:?}");
        }
    }

    #[test]
    fn mirrors_title_and_description_into_plain_rss() {
        let item: Item = sample().into();
        assert_eq!(item.title.as_deref(), Some("Test"));
        assert_eq!(item.description.as_deref(), Some("Description"));
        let guid = item.guid.unwrap();
        assert_eq!((guid.value.as_str(), guid.permalink), ("abc", false));
    }
}
