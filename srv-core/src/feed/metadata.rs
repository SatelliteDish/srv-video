use rss::extension::Extension;
use serde::{Deserialize, Serialize};
use const_format::concatcp;
use std::collections::{
    BTreeMap,
    HashMap,
};
use crate::feed::FeedError;

use super::EXTENSION_PREFIX;

pub const METADATA_KEY: &str = concatcp![EXTENSION_PREFIX,":Meta"];
const TITLE_KEY: &str = concatcp![EXTENSION_PREFIX,":Title"];
const TAG_KEY: &str = concatcp![EXTENSION_PREFIX,":Tag"];
const RELATED_KEY: &str = concatcp![EXTENSION_PREFIX,":Related"];
const THUMBNAIL_KEY: &str = concatcp![EXTENSION_PREFIX,":Thumbnail"];
const DESCRIPTION_KEY: &str = concatcp![EXTENSION_PREFIX,":Description"];
const REFERENCE_KEY: &str = concatcp![EXTENSION_PREFIX,":Reference"];

#[derive(Debug,Clone,Serialize,Deserialize, PartialEq)]
pub struct VideoMetadata {
    pub title: String,
    pub thumbnail: Option<String>, // URL to the thumbnail image
    pub description: Option<String>, // Video description
    pub tags: Vec<String>, // Tags for the video, like a hashtag
    // Links to things mentioned in the video. Could be stuff like sponsor links or it could be
    // things like a list of sources, or attribution for clips used
    pub references: HashMap<String,Vec<String>>,
    pub related: Vec<String>, // Used to populate suggested videos
}

impl From<VideoMetadata> for BTreeMap<String,Vec<Extension>> {
    fn from(value: VideoMetadata) -> Self {
        let mut out = BTreeMap::from([
            (
                TITLE_KEY.to_string(),
                vec![Extension{
                    name: TITLE_KEY.to_string(),
                    value: Some(value.title),
                    attrs: BTreeMap::new(),
                    children: BTreeMap::new(),
                }],
            ),
            (
                TAG_KEY.to_string(),
                value.tags.into_iter().map(|cat| Extension {
                    name: TAG_KEY.to_string(),
                    value: Some(cat),
                    attrs: BTreeMap::new(),
                    children: BTreeMap::new(),
                }).collect(),
            ),
            (
                RELATED_KEY.to_string(),
                value.related.into_iter().map(|rel| Extension {
                    name: RELATED_KEY.to_string(),
                    value: Some(rel),
                    attrs: BTreeMap::new(),
                    children: BTreeMap::new(),
                }).collect(),
            ),
        ]);
        if let Some(thumb) = value.thumbnail {
            out.insert(
                THUMBNAIL_KEY.to_string(),
                vec![Extension{
                    name: THUMBNAIL_KEY.to_string(),
                    value: Some(thumb),
                    attrs: BTreeMap::new(),
                    children: BTreeMap::new(),
                }],
            );
        }
        if let Some(desc) = value.description {
            out.insert(
                DESCRIPTION_KEY.to_string(),
                vec![Extension{
                    name: DESCRIPTION_KEY.into(),
                    value: Some(desc),
                    attrs: BTreeMap::new(),
                    children: BTreeMap::new(),
                }],
            );
        }

        let references = value.references.into_iter()
            .map(|(title, v)| v.into_iter().map(move|url| (title.clone(), url)))
            .flatten();
        out.insert(REFERENCE_KEY.to_string(), references.map(|(title,url)| Extension {
            name: REFERENCE_KEY.to_string(),
            value: Some(url),
            attrs: BTreeMap::from([("title".to_string(), title)]),
            children: BTreeMap::new(),
        }).collect());

        out
    }
}

impl From<VideoMetadata> for Extension {
    fn from(value: VideoMetadata) -> Self {
        Self {
            name: METADATA_KEY.to_string(),
            value: None,
            attrs: BTreeMap::new(),
            children: value.into(),
        }
    }
}

impl TryFrom<Extension> for VideoMetadata {
    type Error = FeedError;
    fn try_from(value: Extension) -> Result<Self, Self::Error> {
        let chld = value.children();
        let title: String = chld.get(TITLE_KEY).map(|ttl| {
            ttl.get(0)
                .map(|t| t.value.clone().ok_or(FeedError::InvalidField {
                    field: TITLE_KEY.into(),
                    value: "None".into(),
                }))
                .ok_or(FeedError::MissingRequiredField(TITLE_KEY.into()))
        }).ok_or(FeedError::MissingRequiredField(TITLE_KEY.into()))???;
        let thumbnail: Option<String> = if let Some(desc) = chld.get(THUMBNAIL_KEY) {
            desc.get(0)
                .map(|d| d.value.clone().ok_or(FeedError::InvalidField {
                    field: THUMBNAIL_KEY.into(),
                    value: "None".into(),
                }))
                .transpose()?
        } else { None };
        let description: Option<String> = if let Some(desc) = chld.get(DESCRIPTION_KEY) {
            desc.get(0)
                .map(|d| d.value.clone().ok_or(FeedError::InvalidField {
                    field: DESCRIPTION_KEY.into(),
                    value: "None".into(),
                }))
                .transpose()?
        } else { None };
        let tags: Vec<String> = chld.get(TAG_KEY).unwrap_or(&vec![])
            .into_iter().map(|ext| ext.value.clone().ok_or(FeedError::InvalidField {
                field: TAG_KEY.into(),
                value: "None".into(),
            }))
            .collect::<Result<_,_>>()?;
        let related: Vec<String> = chld.get(RELATED_KEY).unwrap_or(&vec![])
            .into_iter().map(|ext| ext.value.clone().ok_or(FeedError::InvalidField {
                field: RELATED_KEY.into(),
                value: "None".into(),
            }))
            .collect::<Result<_,_>>()?;
        let references: HashMap<String, Vec<String>> = chld.get(REFERENCE_KEY).unwrap_or(&vec![])
            .into_iter()
            .map(|ext| {

                let key = ext.attrs.get("title")
                    .ok_or(FeedError::MissingRequiredField(concatcp![REFERENCE_KEY,"[title]"].into()))?;
                let val = ext.value.clone()
                    .ok_or(FeedError::InvalidField {
                        field: REFERENCE_KEY.into(),
                        value: "None".into(),
                    })?;
                Ok((key.clone(), val))
            })
            .collect::<Result<Vec<(String, String)>, FeedError>>()?
            .into_iter()
            .fold(HashMap::new(), |mut map, (k, v)| {
                map.entry(k).or_insert_with(Vec::new).push(v);
                map
            });


        Ok(VideoMetadata {
            title,
            thumbnail,
            description,
            tags,
            related,
            references,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_and_deserializes() {
        let metadata = VideoMetadata {
            title: "Test".into(),
            thumbnail: Some("Test".into()),
            description: Some("Description".into()),
            tags: vec![
                "Some".into(),
                "good".into(),
                "categories".into(),
            ],
            related: vec![
                "A".into(),
                "few".into(),
                "related".into(),
                "videos".into(),
            ],
            references: HashMap::from([
                (
                    "Sources".into(),
                    vec![
                        "wikipedia.com".into(),
                    ],
                ),
            ]),
        };

        let transformed: Extension = metadata.clone().into();

        assert_eq!(metadata, transformed.try_into().expect("Could not parse transformed metadata"));
    }
}
