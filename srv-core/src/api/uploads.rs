//! Uploading a video, in parts, so that an interrupted upload can carry on where it stopped.
//!
//! 1. `POST` [`CreateUpload`] to [`FEED_UPLOADS`], giving an [`UploadSession`] that says how to
//!    divide the file.
//! 2. `POST` [`PartsRequest`] to [`PARTS`] for somewhere to send each part. These [`PartUrls`] can
//!    be on another service, and need no login, so never send a bearer token to them. One starting
//!    with `/` is relative to the host's base URL.
//! 3. `PUT` each part's bytes to its URL, in any order, with `Content-Length` set. The response's
//!    `ETag` header is that part's etag.
//! 4. `POST` [`CompleteUpload`], with every part's etag, to [`COMPLETE`]. This gives the video,
//!    which is usually still [`Pending`](crate::host::video::VideoStatus::Pending) conversion.
//!
//! To carry on after an interruption, `GET` [`UPLOAD`] says which parts arrived. `DELETE` gives up.
//! All of these are for the feed's owner and admins, except sending the parts.
use serde::{Deserialize, Serialize};

pub use crate::host::upload::{MAX_PARTS, UploadSession, UploadedPart};
use crate::feed::VideoMetadata;

/// `POST` [`CreateUpload`].
pub const FEED_UPLOADS: &str = "/api/v1/feeds/{slug}/uploads";
/// `GET` the [`UploadSession`], or `DELETE` to give up.
pub const UPLOAD: &str = "/api/v1/uploads/{id}";
/// `POST` [`PartsRequest`], giving [`PartUrls`].
pub const PARTS: &str = "/api/v1/uploads/{id}/parts";
/// `POST` [`CompleteUpload`], giving the video.
pub const COMPLETE: &str = "/api/v1/uploads/{id}/complete";

/// The most part URLs to ask for at once.
pub const MAX_PART_URLS: usize = 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateUpload {
    pub meta: VideoMetadata,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartsRequest {
    pub numbers: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartUrl {
    pub number: u64,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartUrls {
    pub parts: Vec<PartUrl>,
    /// Unix seconds. Ask again for any not sent by then.
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompleteUpload {
    pub parts: Vec<UploadedPart>,
}
