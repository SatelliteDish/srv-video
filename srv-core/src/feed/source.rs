use rss::extension::Extension;
use serde::{Deserialize, Serialize};

use super::{FeedError, ext};
use crate::protocol::HLS_MIME;

pub(super) const SOURCE_KEY: &str = "source";
const URL_ATTR: &str = "url";
const MIME_ATTR: &str = "mime";
const WIDTH_ATTR: &str = "width";
const HEIGHT_ATTR: &str = "height";

/// One playable copy of a video. Serialized as `<srv:source url=".." mime=".." [width height] />`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoSource {
    pub url: String,
    /// The video's size, if known. A [dynamic](Self::is_dynamic) source has none.
    pub dimensions: Option<(u64, u64)>,
    pub mime: String,
}

impl VideoSource {
    /// Whether this source scales on demand: its URL takes a "d" query param in the form
    /// "<WIDTH>x<HEIGHT>", and the host serves the closest resolution it offers.
    pub fn is_dynamic(&self) -> bool {
        self.mime == HLS_MIME
    }

    /// This source's URL, asking for a particular size. See [`is_dynamic`](Self::is_dynamic).
    pub fn at_dimensions(&self, width: u64, height: u64) -> String {
        let separator = if self.url.contains('?') { '&' } else { '?' };
        format!("{}{separator}d={width}x{height}", self.url)
    }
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
    fn asks_for_dimensions_alongside_any_token() {
        let hls = |url: &str| VideoSource { url: url.into(), dimensions: None, mime: HLS_MIME.into() };
        assert!(hls("https://x/hls").is_dynamic());
        assert!(!sample().is_dynamic());
        assert_eq!(hls("https://x/hls").at_dimensions(1280, 720), "https://x/hls?d=1280x720");
        assert_eq!(hls("https://x/hls?access=t").at_dimensions(1280, 720), "https://x/hls?access=t&d=1280x720");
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
