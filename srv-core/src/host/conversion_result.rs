//! How a conversion that ran somewhere else went, which it leaves in object storage, as it can't
//! touch the database. Whatever has that access reads this, and sets the video's status.
use serde::{Deserialize, Serialize};

use super::{Host, transcode::MediaInfo, video};
use crate::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversionResult {
    Converted { size: u64, media: MediaInfo },
    Failed { error: String },
}

/// Where a conversion leaves its result.
pub fn result_key(id: &str) -> String {
    format!("conversions/{id}.json")
}

/// The most of a conversion's error to keep, as it's shown to the owner.
const MAX_ERROR_CHARS: usize = 500;

impl ConversionResult {
    /// Sets the video's status from this.
    pub fn apply(&self, host: &Host, id: &str, input_key: &str) -> Result<()> {
        match self {
            Self::Converted { size, media } => video::record_converted(host, id, input_key, *size, media),
            Self::Failed { error } => {
                let error: String = error.chars().take(MAX_ERROR_CHARS).collect();
                video::fail_by_id(host, id, &error)
            }
        }
    }
}
