use rss::extension::Extension;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::ext::{self, Problems};

pub(super) const METADATA_KEY: &str = "Meta";
const TITLE_KEY: &str = "Title";
const TAG_KEY: &str = "Tag";
const RELATED_KEY: &str = "Related";
const THUMBNAIL_KEY: &str = "Thumbnail";
const DESCRIPTION_KEY: &str = "Description";
const REFERENCE_KEY: &str = "Reference";
const REFERENCE_TITLE_ATTR: &str = "title";

/// Metadata for a video. Serialized as `<srv:Meta>`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct VideoMetadata {
    /// The title for the video
    pub title: String,
    /// URL to the thumbnail image (Optional)
    pub thumbnail: Option<String>,
    /// The video's description (Optional)
    pub description: Option<String>,
    /// Tags for the video, like a hashtag
    pub tags: Vec<String>,
    /// Links to things mentioned in the video. Could be stuff like sponsor links or it could be
    /// things like a list of sources, or attribution for clips used
    pub references: HashMap<String, Vec<String>>,
    /// Other srv videos the creator recommends, as [`VideoRef`](super::VideoRef) links
    /// (`<feed URL>#<guid>`). Viewers' recommendations start from these.
    pub related: Vec<String>,
}

impl From<VideoMetadata> for Extension {
    fn from(meta: VideoMetadata) -> Self {
        let VideoMetadata { title, thumbnail, description, tags, references, related } = meta;
        // Empty text doesn't survive XML: it would come back as an element with no value.
        let filled = |text: &String| !text.is_empty();

        let children = std::iter::once(ext::text(TITLE_KEY, title))
            .chain(thumbnail.filter(filled).map(|t| ext::text(THUMBNAIL_KEY, t)))
            .chain(description.filter(filled).map(|d| ext::text(DESCRIPTION_KEY, d)))
            .chain(tags.into_iter().filter(filled).map(|t| ext::text(TAG_KEY, t)))
            .chain(related.into_iter().filter(filled).map(|r| ext::text(RELATED_KEY, r)))
            .chain(references.into_iter().flat_map(|(title, urls)| {
                urls.into_iter().filter(filled).map(move |url| Extension {
                    value: Some(url),
                    ..ext::with_attrs(REFERENCE_KEY, [(REFERENCE_TITLE_ATTR, title.clone())])
                })
            }));

        ext::parent(METADATA_KEY, children)
    }
}

impl VideoMetadata {
    /// Takes the `srv:Meta` element itself. The title is empty if there isn't one.
    pub(super) fn read(meta: &Extension, problems: &mut Problems) -> Self {
        let fields = &meta.children;

        let mut references: HashMap<String, Vec<String>> = HashMap::new();
        for reference in ext::all(fields, REFERENCE_KEY) {
            let Some(title) = ext::noted(ext::required_attr(reference, REFERENCE_TITLE_ATTR), problems) else { continue };
            if let Some(url) = reference.value.clone().filter(|url| !url.is_empty()) {
                references.entry(title).or_default().push(url);
            }
        }

        VideoMetadata {
            title: ext::noted(ext::required_text(fields, TITLE_KEY), problems).unwrap_or_default(),
            thumbnail: ext::optional_text(fields, THUMBNAIL_KEY),
            description: ext::optional_text(fields, DESCRIPTION_KEY),
            tags: ext::all_text(fields, TAG_KEY),
            related: ext::all_text(fields, RELATED_KEY),
            references,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn sample() -> VideoMetadata {
        VideoMetadata {
            title: "Test".into(),
            thumbnail: Some("https://example.com/thumb.png".into()),
            description: Some("Description".into()),
            tags: vec!["Some".into(), "good".into(), "categories".into()],
            related: vec!["A".into(), "few".into(), "related".into(), "videos".into()],
            references: HashMap::from([(
                "Sources".into(),
                vec!["wikipedia.com".into(), "example.com".into()],
            )]),
        }
    }

    #[test]
    fn round_trips() {
        let meta = sample();
        let ext: Extension = meta.clone().into();
        assert_eq!(ext.name, "srv:Meta");
        assert_eq!(meta, read(&ext, 0));
    }

    #[test]
    fn optional_fields_may_be_absent() {
        let meta = VideoMetadata { title: "Only a title".into(), ..Default::default() };
        let ext: Extension = meta.clone().into();
        assert_eq!(meta, read(&ext, 0));
    }

    #[test]
    fn what_cant_be_read_is_left_out() {
        assert_eq!(read(&ext::parent(METADATA_KEY, []), 1), VideoMetadata::default());
        let meta = ext::parent(METADATA_KEY, [ext::text(TITLE_KEY, "t"), ext::text(REFERENCE_KEY, "https://a")]);
        assert_eq!(read(&meta, 1), VideoMetadata { title: "t".into(), ..Default::default() });
    }

    fn read(ext: &Extension, expected_problems: usize) -> VideoMetadata {
        let mut problems = Problems::new();
        let meta = VideoMetadata::read(ext, &mut problems);
        assert_eq!(problems.len(), expected_problems, "{problems:?}");
        meta
    }
}
