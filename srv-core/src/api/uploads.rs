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
/// `PUT` one part's bytes, if a host's part URLs lead to it, as `srv-daemon`'s do.
pub const PART: &str = "/api/v1/uploads/{id}/parts/{number}";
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

#[cfg(feature = "client")]
mod client {
    use super::*;
    use crate::{Error, Result, api::{ApiClient, path, videos::VideoInfo}};
    use bytes::Bytes;
    use futures_util::stream;
    use reqwest::{StatusCode, header::{CONTENT_LENGTH, ETAG}};
    use std::{
        io::SeekFrom,
        path::Path,
        sync::{Arc, atomic::{AtomicU64, Ordering}},
        time::Duration,
    };
    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

    /// How many times to try each part before giving up, waiting longer between each.
    const MAX_PART_ATTEMPTS: u32 = 5;
    /// How long one part may take. Long enough for 16 MiB on a poor connection, so that a stalled
    /// connection gets noticed and retried rather than waiting forever.
    const PART_TIMEOUT: Duration = Duration::from_secs(15 * 60);
    /// How finely progress is reported within a part.
    const PROGRESS_CHUNK: usize = 256 * 1024;
    /// How many part URLs to ask for at once, as they can expire before they're used.
    const URL_BATCH: usize = 16;

    impl ApiClient {
        pub async fn start_upload(&self, feed: &str, meta: &VideoMetadata, size: u64) -> Result<UploadSession> {
            let url = self.url(&path(FEED_UPLOADS, "{slug}", feed));
            let body = CreateUpload { meta: meta.clone(), size };
            self.authed(|http| http.post(&url).json(&body)).await
        }

        pub async fn upload_session(&self, id: &str) -> Result<UploadSession> {
            let url = self.url(&path(UPLOAD, "{id}", id));
            self.authed(|http| http.get(&url)).await
        }

        pub async fn abort_upload(&self, id: &str) -> Result<()> {
            let url = self.url(&path(UPLOAD, "{id}", id));
            self.authed(|http| http.delete(&url)).await
        }

        /// Sends whatever hasn't arrived yet of the upload `id`, which must be the same `file`
        /// it was started with, and finishes it. Reports `(bytes_done, bytes_total)`.
        pub async fn resume_upload(&self, id: &str, file: &Path, progress: impl Fn(u64, u64) + Send + Sync + 'static) -> Result<VideoInfo> {
            let session = self.upload_session(id).await?;
            let mut source = tokio::fs::File::open(file).await?;
            let found = source.metadata().await?.len();
            if found != session.size {
                return Err(Error::Invalid(format!("this upload is for a file of {} bytes, and that one is {found}", session.size)));
            }

            let mut parts = session.parts.clone();
            // Never backwards, even when a part has to start over.
            let furthest = AtomicU64::new(0);
            let progress = Arc::new(move |done: u64, total: u64| progress(furthest.fetch_max(done, Ordering::Relaxed).max(done), total));
            let missing: Vec<u64> = (1..=session.part_count).filter(|n| !parts.iter().any(|p| p.number == *n)).collect();
            let mut done: u64 = parts.iter().map(|p| part_len(&session, p.number)).sum();
            progress(done, session.size);
            for batch in missing.chunks(URL_BATCH) {
                let urls = self.part_urls(id, batch).await?;
                for part in urls.parts {
                    let len = part_len(&session, part.number);
                    let mut bytes = vec![0; len as usize];
                    source.seek(SeekFrom::Start((part.number - 1) * session.part_size)).await?;
                    source.read_exact(&mut bytes).await?;
                    let etag = self.send_part(id, part, Bytes::from(bytes), done, session.size, progress.clone()).await?;
                    done += len;
                    parts.push(etag);
                }
            }
            self.complete_upload(id, parts).await
        }

        async fn part_urls(&self, id: &str, numbers: &[u64]) -> Result<PartUrls> {
            let url = self.url(&path(PARTS, "{id}", id));
            let body = PartsRequest { numbers: numbers.to_vec() };
            self.authed(|http| http.post(&url).json(&body)).await
        }

        async fn complete_upload(&self, id: &str, mut parts: Vec<UploadedPart>) -> Result<VideoInfo> {
            parts.sort_by_key(|part| part.number);
            let url = self.url(&path(COMPLETE, "{id}", id));
            let body = CompleteUpload { parts };
            self.authed(|http| http.post(&url).json(&body)).await
        }

        /// Sends one part, trying again if that fails, with a fresh URL each time as it may be why.
        async fn send_part(
            &self,
            id: &str,
            part: PartUrl,
            bytes: Bytes,
            done: u64,
            total: u64,
            progress: Arc<impl Fn(u64, u64) + Send + Sync + 'static>,
        ) -> Result<UploadedPart> {
            let number = part.number;
            let mut url = part.url;
            let mut attempt = 0;
            loop {
                attempt += 1;
                let error = match self.put_part(&url, bytes.clone(), done, total, progress.clone()).await {
                    Ok(etag) => return Ok(UploadedPart { number, etag }),
                    Err(e) => e,
                };
                if attempt >= MAX_PART_ATTEMPTS || matches!(error, Error::Invalid(_)) {
                    return Err(error);
                }
                tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                // If that fails too then the old URL gets another try: the connection's the
                // likely problem, and that's what the waiting is for.
                if let Ok(mut fresh) = self.part_urls(id, &[number]).await
                    && let Some(fresh) = fresh.parts.pop()
                {
                    url = fresh.url;
                }
            }
        }

        /// The upload itself. No login goes with it: the URL is the permission, and it can be on
        /// another service that shouldn't see this host's tokens.
        async fn put_part(
            &self,
            url: &str,
            bytes: Bytes,
            done: u64,
            total: u64,
            progress: Arc<impl Fn(u64, u64) + Send + Sync + 'static>,
        ) -> Result<String> {
            let target = match url.strip_prefix('/') {
                Some(_) => self.url(url),
                None => url.to_string(),
            };
            if !(target.starts_with("https://") || target.starts_with("http://")) {
                return Err(Error::Invalid(format!("this host gave an odd place to upload to: {target}")));
            }
            let len = bytes.len();
            let chunks = stream::iter((0..len).step_by(PROGRESS_CHUNK).map(move |start| {
                let end = (start + PROGRESS_CHUNK).min(len);
                progress(done + end as u64, total);
                Ok::<_, std::convert::Infallible>(bytes.slice(start..end))
            }));
            let send = self.http().put(&target).header(CONTENT_LENGTH, len).body(reqwest::Body::wrap_stream(chunks)).send();
            let response = tokio::time::timeout(PART_TIMEOUT, send).await.map_err(|_| Error::Io(std::io::Error::other("sending a part timed out")))??;
            let status = response.status();
            if status.is_success() {
                return response
                    .headers()
                    .get(ETAG)
                    .and_then(|etag| etag.to_str().ok())
                    .map(str::to_string)
                    .ok_or_else(|| Error::Invalid("this host didn't say it received a part (no ETag)".into()));
            }
            // A request that would fail the same way again shouldn't be retried, except that a
            // refusal can just mean the URL expired.
            let body = response.text().await.unwrap_or_default();
            let message = format!("sending a part failed ({status}): {}", body.chars().take(200).collect::<String>());
            Err(if status == StatusCode::BAD_REQUEST || status == StatusCode::PAYLOAD_TOO_LARGE { Error::Invalid(message) } else { Error::Io(std::io::Error::other(message)) })
        }
    }

    fn part_len(session: &UploadSession, number: u64) -> u64 {
        session.part_size.min(session.size - (number - 1) * session.part_size)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parts_add_up() {
            let session = UploadSession { id: "x".into(), feed: "f".into(), size: 25, part_size: 10, part_count: 3, expires_at: 0, parts: Vec::new() };
            assert_eq!((1..=3).map(|n| part_len(&session, n)).collect::<Vec<_>>(), [10, 10, 5]);
        }
    }
}
