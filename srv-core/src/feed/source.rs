use rss::extension::Extension;
use serde::{Deserialize, Serialize};

use super::{FeedError, ext};

pub(super) const SOURCE_KEY: &str = "source";
const URL_ATTR: &str = "url";
const MIME_ATTR: &str = "mime";
const WIDTH_ATTR: &str = "width";
const HEIGHT_ATTR: &str = "height";

// TODO - Create allowed source dimensions:
// - dynamic
// - 480p 720 x 480
// - 720p 1080 x 720
// - 1080p 1920 x 1080
//
// Sketch of the intended shape:
//
// pub enum VideoMime { WebM, Mp4 }
// pub enum VideoSourceType {
//     Dynamic,
//     Static { sd: bool, hd: bool, fhd: bool, mimes: Vec<VideoMime> },
// }
// pub struct VideoSource { pub url: String, pub source_type: VideoSourceType }

/// One playable copy of a video. Serialized as `<srv:source url=".." mime=".." [width height] />`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoSource {
    pub url: String,
    /// If none provided, endpoint is dynamic and takes a "d" query param that takes an "x"
    /// separated string in the form of "<WIDTH>x<HEIGHT>"
    pub dimensions: Option<(u64, u64)>,
    pub mime: String,
}

impl From<VideoSource> for Extension {
    fn from(src: VideoSource) -> Self {
        let mut attrs = vec![(URL_ATTR, src.url), (MIME_ATTR, src.mime)];
        if let Some((width, height)) = src.dimensions {
            attrs.push((WIDTH_ATTR, width.to_string()));
            attrs.push((HEIGHT_ATTR, height.to_string()));
        }
        ext::with_attrs(SOURCE_KEY, attrs)
    }
}

impl TryFrom<&Extension> for VideoSource {
    type Error = FeedError;

    fn try_from(src: &Extension) -> Result<Self, Self::Error> {
        let width = src.attrs.get(WIDTH_ATTR);
        let height = src.attrs.get(HEIGHT_ATTR);
        let dimensions = match (width, height) {
            (Some(w), Some(h)) => Some((ext::parse(WIDTH_ATTR, w)?, ext::parse(HEIGHT_ATTR, h)?)),
            (None, None) => None,
            (Some(_), None) => return Err(FeedError::MissingRequiredField(HEIGHT_ATTR.into())),
            (None, Some(_)) => return Err(FeedError::MissingRequiredField(WIDTH_ATTR.into())),
        };

        Ok(VideoSource {
            url: ext::required_attr(src, URL_ATTR)?,
            mime: ext::required_attr(src, MIME_ATTR)?,
            dimensions,
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn sample() -> VideoSource {
        VideoSource {
            url: "https://example.com/stream/abc".into(),
            dimensions: Some((1920, 1080)),
            mime: "video/mp4".into(),
        }
    }

    #[test]
    fn round_trips_with_and_without_dimensions() {
        for src in [sample(), VideoSource { dimensions: None, ..sample() }] {
            let ext: Extension = src.clone().into();
            assert_eq!(src, VideoSource::try_from(&ext).unwrap());
        }
    }

    #[test]
    fn rejects_half_specified_dimensions() {
        let mut ext: Extension = sample().into();
        ext.attrs.remove(HEIGHT_ATTR);
        assert!(VideoSource::try_from(&ext).is_err());
    }

    #[test]
    fn rejects_non_numeric_dimensions() {
        let mut ext: Extension = sample().into();
        ext.attrs.insert(WIDTH_ATTR.into(), "wide".into());
        assert!(matches!(VideoSource::try_from(&ext), Err(FeedError::InvalidField { .. })));
    }
}
