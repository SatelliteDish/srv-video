use rss::{
    Item as RssItem,
    extension::Extension,
};
use serde::{Deserialize, Serialize};
use const_format::concatcp;
use std::collections::{
    BTreeMap,
};

use super::{
    VideoSource,
    EXTENSION_PREFIX,
    FeedError,
    metadata::{
        VideoMetadata,
        METADATA_KEY,
    },
};

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct VideoPost {
    pub meta: VideoMetadata,
    pub comment_url: Option<String>,
    pub rating_url: Option<String>,
    pub src_set: Vec<VideoSource>,
}

impl From<VideoPost> for BTreeMap<String, Vec<Extension>> {
    fn from(value: VideoPost) -> Self {
        let VideoPost { meta, comment_url, rating_url, src_set } = value;
        let mut out: Self = BTreeMap::new();
        out.insert(
            METADATA_KEY.to_string(),
            vec![meta.into()],
        );
        if let Some(url) = comment_url {
            let name = format!("{EXTENSION_PREFIX}:comments");
            out.insert(
                name.clone(),
                vec![Extension {
                    name,
                    value: None,
                    attrs: [("url".to_string(),url)].into(),
                    children: BTreeMap::new(),
                }],
            );
        }
        if let Some(url) = rating_url {
            let name = format!("{EXTENSION_PREFIX}:ratings");
            out.insert(
                name.clone(),
                vec![Extension {
                    name,
                    value: None,
                    attrs: [("url".to_string(),url)].into(),
                    children: BTreeMap::new(),
                }],
            );
        }
        out.insert(
            format!("{EXTENSION_PREFIX}:sources"),
            vec![Extension {
                name: format!("{EXTENSION_PREFIX}:sources"),
                value: None,
                attrs: BTreeMap::new(),
                children: BTreeMap::from([
                    (
                        "source".to_string(),
                        src_set.into_iter().map(VideoSource::into).collect(),
                    )
                ]),
            }],
        );

        out
    }
}


impl From<VideoPost> for RssItem {
    fn from(value: VideoPost) -> Self {
        Self {
            title: Some(value.meta.title.clone()),
            description: value.meta.description.clone(),
            extensions: BTreeMap::from([(format!("{EXTENSION_PREFIX}"),value.into())]),
            ..Default::default()
        }
    }
}

impl TryFrom<RssItem> for VideoPost {
    type Error = FeedError;
    fn try_from(value: RssItem) -> Result<Self, Self::Error> {
        let ext = value.extensions.get(EXTENSION_PREFIX)
            .ok_or(FeedError::MissingRequiredField(EXTENSION_PREFIX.into()))?;

        let url_attr = |key: &str| -> Option<String> {
            ext.get(key)
                .and_then(|v| v.first())
                .and_then(|e| e.attrs.get("url").cloned())
        };

        let meta_ext = ext.get("Meta")
            .and_then(|v| v.first())
            .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX, ":Meta"].into()))?;

        let src_set = ext.get("sources")
            .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX, ":sources"].into()))?
            .iter()
            .flat_map(|s| s.children.get("source").into_iter().flatten())
            .map(|src| VideoSource::try_from(src.attrs.clone()))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(VideoPost {
            meta: VideoMetadata::try_from(meta_ext.clone())?,
            comment_url: url_attr("comments"),
            rating_url: url_attr("ratings"),
            src_set,
        })
    }
}


#[cfg(test)]
mod test {
    use super::*;

}
