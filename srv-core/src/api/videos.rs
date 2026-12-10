//! Videos: listing, editing and deleting. Owners of the feed and admins only. Uploading is in
//! [`uploads`](super::uploads).
pub use crate::{feed::VideoMetadata, host::video::{VideoInfo, VideoPage}};

/// `GET`: a [`VideoPage`] of the feed's videos, newest first. Takes `limit` (at most [`MAX_PAGE`]) and
/// `after`, which is the last page's `next`.
pub const FEED_VIDEOS: &str = "/api/v1/feeds/{slug}/videos";
/// How many videos a page can have. Also what a page has if the request doesn't say.
pub const MAX_PAGE: usize = 200;
/// `PUT` [`VideoMetadata`], `DELETE`.
pub const VIDEO: &str = "/api/v1/videos/{id}";
/// `PUT` the image file as the body (PNG, JPEG or WebP, up to
/// [`MAX_IMAGE_BYTES`](crate::protocol::MAX_IMAGE_BYTES)).
pub const VIDEO_THUMBNAIL: &str = "/api/v1/videos/{id}/thumbnail";

#[cfg(feature = "client")]
impl super::ApiClient {
    /// All of a feed's videos, however many pages that takes.
    pub async fn list_videos(&self, feed: &str) -> crate::Result<Vec<VideoInfo>> {
        let url = self.url(&super::path(FEED_VIDEOS, "{slug}", feed));
        let (mut videos, mut after) = (Vec::new(), None::<String>);
        loop {
            let target = match &after {
                Some(after) => reqwest::Url::parse_with_params(&url, [("after", after)]).map_err(|e| crate::Error::Invalid(e.to_string()))?.to_string(),
                None => url.clone(),
            };
            let page: VideoPage = self.authed(|http| http.get(&target)).await?;
            videos.extend(page.videos);
            after = page.next;
            if after.is_none() {
                return Ok(videos);
            }
        }
    }

    /// Uploads `file` to `feed`, calling `progress(bytes_sent, total)` as it goes, and trying again
    /// if the connection fails partway. Dropping the future cancels the upload, and the host
    /// discards what it received.
    pub async fn upload(
        &self,
        feed: &str,
        file: &std::path::Path,
        meta: &VideoMetadata,
        thumbnail: Option<&std::path::Path>,
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> crate::Result<VideoInfo> {
        // Checked first, as the video can take hours and shouldn't fail afterwards.
        let image = match thumbnail {
            Some(path) => {
                let bytes = tokio::fs::read(path).await?;
                crate::host::image::validate(&bytes, "thumbnail")?;
                Some(path)
            }
            None => None,
        };
        let size = tokio::fs::metadata(file).await?.len();
        let session = self.start_upload(feed, meta, size).await?;

        let mut abandon = AbortOnDrop { client: self.clone(), id: Some(session.id.clone()) };
        let video = self.resume_upload(&session.id, file, progress).await?;
        abandon.id = None;

        match image {
            Some(path) => self
                .set_video_thumbnail(&video.id, path)
                .await
                .map_err(|e| crate::Error::Invalid(format!("the video was uploaded, but its thumbnail wasn't: {e}"))),
            None => Ok(video),
        }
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

/// Tells the host to discard an upload that stopped before finishing.
#[cfg(feature = "client")]
struct AbortOnDrop {
    client: super::ApiClient,
    id: Option<String>,
}

#[cfg(feature = "client")]
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let (Some(id), Ok(runtime)) = (self.id.take(), tokio::runtime::Handle::try_current()) {
            let client = self.client.clone();
            runtime.spawn(async move { let _ = client.abort_upload(&id).await; });
        }
    }
}
