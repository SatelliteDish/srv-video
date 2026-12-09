use rss::{Guid, Item};
use serde::{Deserialize, Serialize};

use super::{
    FeedError, VideoMetadata, VideoSource, ext,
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
    /// Where viewers read and post comments (see `api::social`).
    pub comment_url: Option<String>,
    /// Where viewers read and set likes/dislikes.
    pub rating_url: Option<String>,
    /// Where viewers read and add to the view count.
    pub views_url: Option<String>,
    pub src_set: Vec<VideoSource>,
}

impl From<VideoPost> for Item {
    fn from(post: VideoPost) -> Self {
        let VideoPost { guid, meta, comment_url, rating_url, views_url, src_set } = post;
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
            extensions: ext::into_extension_map(srv),
            ..Default::default()
        }
    }
}

impl TryFrom<&Item> for VideoPost {
    type Error = FeedError;

    fn try_from(item: &Item) -> Result<Self, Self::Error> {
        let srv = ext::srv_elements(&item.extensions)?;
        let url_of = |key| ext::first(srv, key).map(|e| ext::required_attr(e, URL_ATTR)).transpose();

        let src_set = ext::all(&ext::require(srv, SOURCES_KEY)?.children, SOURCE_KEY)
            .iter()
            .map(VideoSource::try_from)
            .collect::<Result<_, _>>()?;

        Ok(VideoPost {
            guid: item.guid.as_ref().map(|g| g.value.clone()),
            meta: VideoMetadata::try_from(ext::require(srv, METADATA_KEY)?)?,
            comment_url: url_of(COMMENTS_KEY)?,
            rating_url: url_of(RATINGS_KEY)?,
            views_url: url_of(VIEWS_KEY)?,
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
            comment_url: Some("https://example.com/comments/abc".into()),
            rating_url: Some("https://example.com/ratings/abc".into()),
            views_url: Some("https://example.com/views/abc".into()),
            src_set: vec![source::tests::sample()],
        }
    }

    #[test]
    fn round_trips() {
        let bare = VideoPost { guid: None, comment_url: None, rating_url: None, views_url: None, ..sample() };
        for post in [sample(), bare] {
            let item: Item = post.clone().into();
            assert_eq!(post, VideoPost::try_from(&item).unwrap());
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
