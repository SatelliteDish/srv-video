//! Videos: listing, uploading, editing and deleting. Owners of the feed and admins only.
//!
//! Uploads are one multipart request, with parts in this order:
//! 1. [`META_PART`]: [`VideoMetadata`] as JSON
//! 2. [`THUMBNAIL_PART`] (optional): PNG, JPEG or WebP bytes
//! 3. [`VIDEO_PART`]: the video file, streamed
//!
//! The server streams the video straight to disk and publishes it only once all of it has
//! arrived, so an interrupted upload leaves nothing behind.
pub use crate::{feed::VideoMetadata, host::video::VideoInfo};

/// `GET`: the feed's videos, newest first. `POST` multipart: upload one.
pub const FEED_VIDEOS: &str = "/api/v1/feeds/{slug}/videos";
/// `PUT` [`VideoMetadata`], `DELETE`.
pub const VIDEO: &str = "/api/v1/videos/{id}";
/// `PUT` the image file as the body (PNG, JPEG or WebP, up to
/// [`MAX_IMAGE_BYTES`](crate::protocol::MAX_IMAGE_BYTES)). For clients that can't send a binary
/// part alongside a streamed video, and for changing a thumbnail later.
pub const VIDEO_THUMBNAIL: &str = "/api/v1/videos/{id}/thumbnail";

pub const META_PART: &str = "meta";
pub const THUMBNAIL_PART: &str = "thumbnail";
pub const VIDEO_PART: &str = "video";

#[cfg(feature = "client")]
impl super::ApiClient {
    pub async fn list_videos(&self, feed: &str) -> crate::Result<Vec<VideoInfo>> {
        let url = self.url(&super::path(FEED_VIDEOS, "{slug}", feed));
        self.authed(|http| http.get(&url)).await
    }

    /// Uploads `file` to `feed`, calling `progress(bytes_sent, total)` as it goes. Dropping
    /// the future cancels the upload, and the server discards what it received.
    pub async fn upload(
        &self,
        feed: &str,
        file: &std::path::Path,
        meta: &VideoMetadata,
        thumbnail: Option<&std::path::Path>,
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> crate::Result<VideoInfo> {
        use futures_util::TryStreamExt as _;
        use reqwest::multipart::{Form, Part};
        use std::sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        };

        // The server rejects a bad feed before reading the body, which would show up here as a
        // reset connection mid-send. Checking first turns that into a clear error.
        self.get_feed(feed).await?;

        let source = tokio::fs::File::open(file).await?;
        let total = source.metadata().await?.len();
        let sent = Arc::new(AtomicU64::new(0));
        let stream = tokio_util::io::ReaderStream::new(source).inspect_ok(move |chunk| {
            let done = sent.fetch_add(chunk.len() as u64, Ordering::Relaxed) + chunk.len() as u64;
            progress(done, total);
        });
        let file_name = file.file_name().map_or("video".into(), |n| n.to_string_lossy().into_owned());

        let mut form = Form::new().part(
            META_PART,
            Part::text(serde_json::to_string(meta)?).mime_str("application/json").expect("valid mime"),
        );
        if let Some(path) = thumbnail {
            form = form.part(THUMBNAIL_PART, Part::bytes(tokio::fs::read(path).await?).file_name("thumbnail"));
        }
        form = form.part(
            VIDEO_PART,
            Part::stream_with_length(reqwest::Body::wrap_stream(stream), total).file_name(file_name),
        );

        // A streamed body can't be replayed, so make sure the token is fresh before sending.
        let token = self.session().await?.token;
        let url = self.url(&super::path(FEED_VIDEOS, "{slug}", feed));
        let response = self.http().post(url).bearer_auth(token).multipart(form).send().await?;
        super::client::parse(response).await
    }

    pub async fn update_video(&self, id: &str, meta: &VideoMetadata) -> crate::Result<VideoInfo> {
        let url = self.url(&super::path(VIDEO, "{id}", id));
        self.authed(|http| http.put(&url).json(meta)).await
    }

    /// Sets or replaces the video's thumbnail from an image file.
    pub async fn set_video_thumbnail(&self, id: &str, file: &std::path::Path) -> crate::Result<VideoInfo> {
        let bytes = tokio::fs::read(file).await?;
        // Checked here too, so an oversized file fails with a clear message before uploading.
        crate::host::image::validate(&bytes, "thumbnail")?;
        let url = self.url(&super::path(VIDEO_THUMBNAIL, "{id}", id));
        self.authed(|http| http.put(&url).header(reqwest::header::CONTENT_TYPE, "application/octet-stream").body(bytes.clone()))
            .await
    }

    pub async fn delete_video(&self, id: &str) -> crate::Result<()> {
        let url = self.url(&super::path(VIDEO, "{id}", id));
        self.authed(|http| http.delete(&url)).await
    }
}
