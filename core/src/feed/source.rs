use rss::extension::Extension;
use serde::{Deserialize, Serialize};
use std::fmt;

use super::{FeedError, ext::{self, Problems}};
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

/// A version of a video that can be picked: the original, or a size from its dynamic source.
#[derive(Debug, Clone, PartialEq)]
pub struct Quality {
    pub label: String,
    pub url: String,
}

impl fmt::Display for Quality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

fn short_side((width, height): (u64, u64)) -> u64 {
    width.min(height)
}

/// What can be picked for a post with these sources, given the sizes its dynamic source
/// offers: the full video, then anything smaller. A scaled copy of the same size would only
/// look worse.
pub fn qualities(sources: &[VideoSource], resolutions: &[(u64, u64)]) -> Vec<Quality> {
    let Some(original) = sources.first() else { return Vec::new() };
    let label = original.dimensions.map_or("Original".to_string(), |d| format!("{}p (original)", short_side(d)));
    let mut out = vec![Quality { label, url: original.url.clone() }];
    if let Some(dynamic) = sources.iter().find(|s| s.is_dynamic()) {
        let limit = original.dimensions.map_or(u64::MAX, short_side);
        out.extend(resolutions.iter().filter(|size| short_side(**size) < limit).map(|&(width, height)| Quality {
            label: format!("{}p", short_side((width, height))),
            url: dynamic.at_dimensions(width, height),
        }));
    }
    out
}

/// The quality someone asked for by name: `original`, `720` or `720p`.
pub fn find_quality<'a>(qualities: &'a [Quality], wanted: &str) -> Option<&'a Quality> {
    let wanted = wanted.trim().to_lowercase();
    if wanted == "original" {
        return qualities.first();
    }
    let number = wanted.strip_suffix('p').unwrap_or(&wanted);
    let name = format!("{number}p");
    qualities.iter().find(|q| q.label == name || q.label.starts_with(&format!("{name} ")))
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

impl VideoSource {
    /// A size that doesn't make sense is the same as not knowing it, but a source can't be used
    /// without its URL and type.
    pub(super) fn read(src: &Extension, problems: &mut Problems) -> Result<Self, FeedError> {
        Ok(VideoSource {
            url: ext::required_attr(src, URL_ATTR)?,
            mime: ext::required_attr(src, MIME_ATTR)?,
            dimensions: ext::noted(dimensions(src), problems).flatten(),
        })
    }
}

fn dimensions(src: &Extension) -> Result<Option<(u64, u64)>, FeedError> {
    match (src.attrs.get(WIDTH_ATTR), src.attrs.get(HEIGHT_ATTR)) {
        (Some(w), Some(h)) => Ok(Some((ext::parse(WIDTH_ATTR, w)?, ext::parse(HEIGHT_ATTR, h)?))),
        (None, None) => Ok(None),
        (Some(_), None) => Err(FeedError::MissingRequiredField(HEIGHT_ATTR.into())),
        (None, Some(_)) => Err(FeedError::MissingRequiredField(WIDTH_ATTR.into())),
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
            let mut problems = Problems::new();
            assert_eq!(src, VideoSource::read(&ext, &mut problems).unwrap());
            assert!(problems.is_empty());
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

    fn sources(dimensions: Option<(u64, u64)>) -> Vec<VideoSource> {
        vec![
            VideoSource { url: "https://x/stream/1?access=t".into(), dimensions, mime: "video/mp4".into() },
            VideoSource { url: "https://x/stream/1/hls?access=t".into(), dimensions: None, mime: HLS_MIME.into() },
        ]
    }

    fn labels(qualities: &[Quality]) -> Vec<String> {
        qualities.iter().map(ToString::to_string).collect()
    }

    const LADDER: [(u64, u64); 3] = [(1920, 1080), (1280, 720), (854, 480)];

    #[test]
    fn offers_the_original_and_anything_smaller() {
        let picks = qualities(&sources(Some((1920, 1080))), &LADDER);
        assert_eq!(labels(&picks), ["1080p (original)", "720p", "480p"]);
        assert_eq!(picks[0].url, "https://x/stream/1?access=t");
        assert_eq!(picks[1].url, "https://x/stream/1/hls?access=t&d=1280x720");
    }

    #[test]
    fn a_larger_original_keeps_every_size() {
        assert_eq!(labels(&qualities(&sources(Some((3840, 2160))), &LADDER)), ["2160p (original)", "1080p", "720p", "480p"]);
    }

    #[test]
    fn portrait_videos_go_by_their_short_side() {
        let picks = qualities(&sources(Some((720, 1280))), &[(720, 1280), (480, 854)]);
        assert_eq!(labels(&picks), ["720p (original)", "480p"]);
        assert_eq!(picks[1].url, "https://x/stream/1/hls?access=t&d=480x854");
    }

    #[test]
    fn without_scaling_theres_only_the_original() {
        let just_one = &sources(Some((1280, 720)))[..1];
        assert_eq!(labels(&qualities(just_one, &LADDER)), ["720p (original)"]);
        assert_eq!(labels(&qualities(&sources(None), &[])), ["Original"]);
        assert!(qualities(&[], &LADDER).is_empty());
    }

    #[test]
    fn finds_qualities_by_name() {
        let picks = qualities(&sources(Some((1920, 1080))), &LADDER);
        let found = |wanted| find_quality(&picks, wanted).map(ToString::to_string);
        for wanted in ["720", "720p", " 720P "] {
            assert_eq!(found(wanted).as_deref(), Some("720p"), "{wanted}");
        }
        assert_eq!(found("original").as_deref(), Some("1080p (original)"));
        assert_eq!(found("1080").as_deref(), Some("1080p (original)"));
        for wanted in ["144", "", "best", "72"] {
            assert_eq!(found(wanted), None, "{wanted}");
        }
    }

    #[test]
    fn sizes_that_dont_make_sense_are_unknown() {
        let mut half: Extension = sample().into();
        half.attrs.remove(HEIGHT_ATTR);
        let mut wide: Extension = sample().into();
        wide.attrs.insert(WIDTH_ATTR.into(), "wide".into());
        for ext in [half, wide] {
            let mut problems = Problems::new();
            assert_eq!(VideoSource::read(&ext, &mut problems).unwrap(), VideoSource { dimensions: None, ..sample() });
            assert_eq!(problems.len(), 1);
        }
    }

    #[test]
    fn a_source_needs_its_url_and_type() {
        for attr in [URL_ATTR, MIME_ATTR] {
            let mut ext: Extension = sample().into();
            ext.attrs.remove(attr);
            assert!(VideoSource::read(&ext, &mut Problems::new()).is_err(), "{attr}");
        }
    }
}
