use rss::Item;
use serde::{Deserialize, Serialize};

use super::{
    FeedError, VideoMetadata, VideoSource, ext,
    metadata::METADATA_KEY,
    source::SOURCE_KEY,
};

const COMMENTS_KEY: &str = "comments";
const RATINGS_KEY: &str = "ratings";
const SOURCES_KEY: &str = "sources";
const URL_ATTR: &str = "url";

/// One video in a feed. Serialized as an RSS `<item>` carrying srv extensions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoPost {
    pub meta: VideoMetadata,
    pub comment_url: Option<String>,
    pub rating_url: Option<String>,
    pub src_set: Vec<VideoSource>,
}

impl From<VideoPost> for Item {
    fn from(post: VideoPost) -> Self {
        let VideoPost { meta, comment_url, rating_url, src_set } = post;
        let (title, description) = (meta.title.clone(), meta.description.clone());

        let srv = std::iter::once(meta.into())
            .chain(comment_url.map(|url| ext::with_attrs(COMMENTS_KEY, [(URL_ATTR, url)])))
            .chain(rating_url.map(|url| ext::with_attrs(RATINGS_KEY, [(URL_ATTR, url)])))
            .chain([ext::parent(SOURCES_KEY, src_set.into_iter().map(Into::into))]);

        Item {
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
            meta: VideoMetadata::try_from(ext::require(srv, METADATA_KEY)?)?,
            comment_url: url_of(COMMENTS_KEY)?,
            rating_url: url_of(RATINGS_KEY)?,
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
            meta: metadata::tests::sample(),
            comment_url: Some("https://example.com/comments/abc".into()),
            rating_url: Some("https://example.com/ratings/abc".into()),
            src_set: vec![source::tests::sample()],
        }
    }

    #[test]
    fn round_trips() {
        for post in [sample(), VideoPost { comment_url: None, rating_url: None, ..sample() }] {
            let item: Item = post.clone().into();
            assert_eq!(post, VideoPost::try_from(&item).unwrap());
        }
    }

    #[test]
    fn mirrors_title_and_description_into_plain_rss() {
        let item: Item = sample().into();
        assert_eq!(item.title.as_deref(), Some("Test"));
        assert_eq!(item.description.as_deref(), Some("Description"));
    }
}
