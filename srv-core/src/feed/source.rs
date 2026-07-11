use rss::extension::Extension;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::{
    EXTENSION_PREFIX,
    FeedError,
};


// TODO - Create allowed source dimensions:
// - dynamic
// - 480p 720 x 480
// - 720p 1080 x 720
// - 1080p 1920 x 1080

// #[derive(Debug,Display, Clone,Serialize,Deserialize)]
// pub enum VideoMime {
//     #[display("video/webm")]
//     WebM,
//     #[display("video/mp4")]
//     Mp4,
// }


// #[derive(Debug,Clone,Serialize,Deserialize)]
// pub enum VideoSourceType {
//     Dynamic,
//     Static {
//         sd: bool,
//         hd: bool,
//         fhd: bool,
//         mimes: Vec<VideoMime>,
//     },
// }

// #[derive(Debug,Clone,Serialize,Deserialize)]
// pub struct VideoSource {
//     pub url: String,
//     pub source_type: VideoSourceType,
// }

// impl VideoSource {
//     pub fn get_qualified_name() -> String {
//         format!("{EXTENSION_PREFIX}:source")
//     }
// }

// impl From<VideoSource> for Vec<BTreeMap<String,String>> {
//     fn from(value: VideoSource) -> Self {
//         match value.source_type {
//             VideoSourceType::Dynamic => {
//                 vec![BTreeMap::from([
//                     ("url".to_string(), value.url),
//                 ])]
//             },
//             VideoSourceType::Static { sd, hd, fhd, mimes } => {
//                 let mut out = BTreeMap::from([
//                     ("url".to_string(), value.url),
//                     ("mime".to_string(), value.mime.to_string()),
//                 ]);
//                 if sd {
//                     out.insert("width".to_string(), width.to_string());
//                     out.insert("height".to_string(), height.to_string());
//                 }

//                 out
//             }
//         }
//     }
// }

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct VideoSource {
    pub url: String,
    // If none provided, endpoint is dynamic and takes a "d" query param that takes an "x" separated
    // string in the form of "<WIDTH>x<HEIGHT>"
    pub dimensions: Option<(u64, u64)>,
    pub mime: String,
}

impl VideoSource {
    pub fn get_qualified_name() -> String {
        format!("{EXTENSION_PREFIX}:source")
    }
}

impl From<VideoSource> for BTreeMap<String,String> {
    fn from(value: VideoSource) -> Self {
        let mut out = BTreeMap::from([
                ("url".to_string(), value.url),
                ("mime".to_string(), value.mime.to_string()),
        ]);
        if let Some((width,height)) = value.dimensions {
            out.insert("width".to_string(), width.to_string());
            out.insert("height".to_string(), height.to_string());
        }

        out
    }
}

impl From<VideoSource> for Extension {
    fn from(value: VideoSource) -> Self {
        Self {
            name: VideoSource::get_qualified_name(),
            value: None,
            attrs: value.into(),
            children: BTreeMap::new(),
        }
    }
}

impl TryFrom<BTreeMap<String, String>> for VideoSource {
    type Error = FeedError;
    fn try_from(value: BTreeMap<String, String>) -> Result<Self, Self::Error> {
        let url = value.get("url")
            .ok_or(FeedError::MissingRequiredField("url".into()))?
            .to_string();
        let mime_str = value.get("mime")
            .ok_or(FeedError::MissingRequiredField("mime".into()))?;
        // let mime: Mime = Mime::from_str(&mime_str)
        //     .map_err(|_| FeedError::InvalidField { field: format!("mime"), value: mime_str.to_string() })?;

        let dimensions = if let Some(width_str) = value.get("width") {
            if let Some(height_str) = value.get("height") {
                Ok(Some((
                    width_str.parse::<u64>()
                        .map_err(|_| FeedError::InvalidField {
                            field: "width".into(),
                            value: width_str.to_owned().into(),
                        })?,
                    height_str.parse::<u64>()
                        .map_err(|_| FeedError::InvalidField {
                            field: "height".into(),
                            value: height_str.to_owned().into(),
                        })?,
                )))
            } else {
                Err(FeedError::MissingRequiredField("height".into()))
            }
        } else if let Some(_) = value.get("height") {
            Err(FeedError::MissingRequiredField("width".into()))
        } else {
            Ok(None)
        }?;

        Ok(VideoSource {
            url,
            mime: mime_str.to_string(),
            dimensions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;


}
