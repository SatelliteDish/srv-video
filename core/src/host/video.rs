//! Videos this host serves, and the upload pipeline that adds them.
//!
//! Files on this machine go through [`StagedUpload`]: bytes are written to a staging file and
//! checked as they arrive, then [`StagedUpload::commit`] moves everything into place and records
//! it. An upload that's dropped without committing deletes whatever it wrote, so a video is either
//! fully stored or not there at all. Uploads over the API come through [`upload`](super::upload).
//!
//! A stored video is converted before viewers can see it (see [`VideoStatus`]). The daemon
//! does this in the background, picking up uploads from any source with [`claim_next_job`].
use nanoid::nanoid;
use super::sql::{self, Optional as _, Row, params};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
};

use super::{Host, StoredFile, feed_store, image, transcode};
use crate::{
    Error, Result,
    api::{self, social},
    dirs,
    feed::{Access, VideoMetadata, VideoPost, VideoRef, VideoSource},
    protocol, unix_now,
};

pub(super) const SCHEMA_V1: &str = "
    CREATE TABLE videos (
        id             TEXT PRIMARY KEY,
        feed           TEXT NOT NULL REFERENCES feeds (slug) ON DELETE CASCADE,
        meta           TEXT NOT NULL,  -- VideoMetadata as JSON
        file           TEXT NOT NULL,  -- relative to the data dir
        mime           TEXT NOT NULL,
        size           INTEGER NOT NULL,
        thumbnail      TEXT,           -- relative to the data dir
        thumbnail_mime TEXT,
        created_at     INTEGER NOT NULL,
        status         TEXT NOT NULL DEFAULT 'ready',  -- see VideoStatus
        status_error   TEXT,           -- why conversion failed
        width          INTEGER,        -- as displayed; NULL if never inspected
        height         INTEGER,
        duration_ms    INTEGER
    );
    CREATE INDEX videos_by_status ON videos (status, created_at);
    CREATE INDEX videos_by_feed ON videos (feed, created_at);
";

/// When whoever's converting a video has to have checked in by, or someone else can take over.
pub(super) const SCHEMA_V2: &str = "
    ALTER TABLE videos ADD COLUMN lease_until INTEGER;
";

const VIDEO_DIR: &str = "videos";
const STAGING_DIR: &str = "videos/.staging";
const THUMBNAIL_DIR: &str = "thumbnails";
/// Chunk size for reading local files into an upload.
pub const CHUNK_SIZE: usize = 8 * 1024 * 1024;

/// Part of a feed's list of videos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoPage {
    pub videos: Vec<VideoInfo>,
    /// Where the next page starts, as `after`. `None` on the last.
    pub next: Option<String>,
}

/// A published video, as listed to its owner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    pub id: String,
    pub feed: String,
    pub meta: VideoMetadata,
    pub mime: String,
    pub size: u64,
    pub has_thumbnail: bool,
    pub created_at: u64,
    #[serde(default)]
    pub views: u64,
    #[serde(default)]
    pub status: VideoStatus,
    /// Why conversion failed, if it did.
    #[serde(default)]
    pub status_error: Option<String>,
    /// Width and height as displayed, once inspected.
    #[serde(default)]
    pub dimensions: Option<(u64, u64)>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

/// Where a video is in its conversion. Viewers only ever see [`Ready`](Self::Ready) videos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoStatus {
    /// Waiting for the daemon to convert it.
    Pending,
    Processing,
    #[default]
    Ready,
    /// Conversion failed. The upload is kept, unserved, until its owner removes it.
    Failed,
}

impl VideoStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Processing => "processing",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    fn parse(status: &str) -> Self {
        match status {
            "pending" => Self::Pending,
            "processing" => Self::Processing,
            "failed" => Self::Failed,
            _ => Self::Ready,
        }
    }
}

impl VideoInfo {
    /// The resolutions this video can be scaled to on demand. Empty if it can't be.
    pub fn scalable_to(&self) -> Vec<u64> {
        match (self.status, self.dimensions, self.duration_ms) {
            (VideoStatus::Ready, Some(dimensions), Some(_)) => transcode::ladder(dimensions),
            _ => Vec::new(),
        }
    }
}

// ---- Media types ----

#[derive(Debug, Clone, Copy, PartialEq)]
struct Media {
    mime: &'static str,
    ext: &'static str,
}

/// Bytes needed to identify a file. Matroska's doctype sits within the first few dozen.
pub(super) const SNIFF_LEN: usize = 64;

/// Identifies a video by its magic bytes. Extensions lie; headers don't.
fn sniff_video(head: &[u8]) -> Option<Media> {
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return Some(if &head[8..12] == b"qt  " {
            Media { mime: "video/quicktime", ext: "mov" }
        } else {
            Media { mime: "video/mp4", ext: "mp4" }
        });
    }
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        let is_webm = head.windows(4).any(|w| w == b"webm");
        return Some(if is_webm {
            Media { mime: "video/webm", ext: "webm" }
        } else {
            Media { mime: "video/x-matroska", ext: "mkv" }
        });
    }
    None
}

fn unsupported_video() -> Error {
    Error::Invalid("unsupported video type: upload an MP4, MOV, WebM or MKV file".into())
}

// ---- Uploading ----

/// Turns a finished file into a video, under `key`. `head` is its first bytes, up to [`SNIFF_LEN`].
/// Files that aren't videos are refused here, as ffmpeg must never be pointed at anything else.
pub(super) fn store_finished_file(host: &Host, id: &str, feed: &str, key: &str, head: &[u8], meta: VideoMetadata, size: u64) -> Result<VideoInfo> {
    let media = sniff_video(head).ok_or_else(unsupported_video)?;
    let info = VideoInfo {
        id: id.to_string(),
        feed: feed.to_string(),
        meta,
        mime: media.mime.to_string(),
        size,
        has_thumbnail: false,
        created_at: unix_now(),
        views: 0,
        status: if will_be_converted(host) { VideoStatus::Pending } else { VideoStatus::Ready },
        status_error: None,
        dimensions: None,
        duration_ms: None,
    };
    host.db.execute(
        "INSERT INTO videos (id, feed, meta, file, mime, size, created_at, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![info.id, info.feed, serde_json::to_string(&info.meta)?, key, info.mime, info.size, info.created_at, info.status.as_str()],
    )?;
    Ok(info)
}

/// The key a finished upload should be kept under on this machine, now its type is known.
pub(super) fn upload_key(id: &str, head: &[u8]) -> Result<String> {
    Ok(format!("{VIDEO_DIR}/{id}.{}", sniff_video(head).ok_or_else(unsupported_video)?.ext))
}

/// Whether a new video waits to be converted. Without ffmpeg, it's published as it is. Conversions
/// can also be somewhere other than this process.
fn will_be_converted(host: &Host) -> bool {
    let config = &host.config.transcode;
    config.enabled && (config.elsewhere || transcode::available(config))
}

/// An upload in progress. See the module docs.
pub struct StagedUpload {
    id: String,
    feed: String,
    data_dir: PathBuf,
    staging: PathBuf,
    file: Option<fs::File>,
    head: Vec<u8>,
    media: Option<Media>,
    written: u64,
    max_bytes: u64,
    /// Files moved into place by a commit that hasn't finished yet.
    placed: Vec<PathBuf>,
    committed: bool,
}

impl StagedUpload {
    /// Starts an upload to `feed`, which must exist.
    pub fn new(host: &Host, feed: &str) -> Result<Self> {
        feed_store::require(host, feed)?;
        let id = nanoid!(12);
        let staging = dirs::ensure_dir(host.data_dir().join(STAGING_DIR))?.join(format!("{id}.part"));
        let file = fs::File::create(&staging)?;
        Ok(Self {
            id,
            feed: feed.to_string(),
            data_dir: host.data_dir().to_path_buf(),
            staging,
            file: Some(file),
            head: Vec::with_capacity(SNIFF_LEN),
            media: None,
            written: 0,
            max_bytes: host.config.max_upload_bytes,
            placed: Vec::new(),
            committed: false,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// Appends the next chunk. Fails as soon as the file is identifiably not a video or
    /// goes over the size limit, so a bad upload stops early.
    pub fn write(&mut self, chunk: &[u8]) -> Result<()> {
        self.written += chunk.len() as u64;
        if self.written > self.max_bytes {
            return Err(Error::Invalid(format!(
                "video is larger than this host's limit of {} MiB",
                self.max_bytes / (1024 * 1024)
            )));
        }
        if self.media.is_none() {
            let take = (SNIFF_LEN - self.head.len()).min(chunk.len());
            self.head.extend_from_slice(&chunk[..take]);
            if self.head.len() >= SNIFF_LEN {
                self.media = Some(sniff_video(&self.head).ok_or_else(unsupported_video)?);
            }
        }
        self.file.as_mut().expect("file is open until commit").write_all(chunk)?;
        Ok(())
    }

    /// Publishes the upload. `thumbnail` is an image file's bytes; to use an image hosted
    /// elsewhere instead, put its URL in `meta.thumbnail` and pass `None`.
    pub fn commit(mut self, host: &Host, mut meta: VideoMetadata, thumbnail: Option<&[u8]>) -> Result<VideoInfo> {
        validate_metadata(&meta)?;
        // Files shorter than SNIFF_LEN are only identified now.
        let media = match self.media {
            Some(media) => media,
            None => sniff_video(&self.head).ok_or_else(unsupported_video)?,
        };
        let thumbnail = thumbnail.map(|bytes| Ok::<_, Error>((bytes, image::validate(bytes, "thumbnail")?))).transpose()?;

        let file = self.file.take().expect("file is open until commit");
        file.sync_all()?;
        drop(file); // Windows can't rename open files.

        // Without ffmpeg, the upload is published as it is. With it, the conversion finds out
        // whether it's readable, as that can take a while for a large file.
        let converting = will_be_converted(host);

        let video_rel = format!("{VIDEO_DIR}/{}.{}", self.id, media.ext);
        host.blobs.put_file(&video_rel, &self.staging, media.mime)?;
        self.placed.extend(host.blobs.local_path(&video_rel));

        let thumbnail_rel = match thumbnail {
            Some((bytes, kind)) => {
                let rel = image::store(&host.blobs, THUMBNAIL_DIR, &self.id, bytes, kind)?;
                self.placed.extend(host.blobs.local_path(&rel));
                meta.thumbnail = None; // rendered from the stored file instead
                Some((rel, kind.mime))
            }
            None => None,
        };

        let info = VideoInfo {
            id: self.id.clone(),
            feed: self.feed.clone(),
            meta,
            mime: media.mime.to_string(),
            size: self.written,
            has_thumbnail: thumbnail_rel.is_some(),
            created_at: unix_now(),
            views: 0,
            status: if converting { VideoStatus::Pending } else { VideoStatus::Ready },
            status_error: None,
            dimensions: None,
            duration_ms: None,
        };
        host.db.execute(
            "INSERT INTO videos (id, feed, meta, file, mime, size, thumbnail, thumbnail_mime, created_at, status, width, height, duration_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                info.id,
                info.feed,
                serde_json::to_string(&info.meta)?,
                video_rel,
                info.mime,
                info.size,
                thumbnail_rel.as_ref().map(|(rel, _)| rel),
                thumbnail_rel.as_ref().map(|(_, mime)| mime),
                info.created_at,
                info.status.as_str(),
                info.dimensions.map(|d| d.0),
                info.dimensions.map(|d| d.1),
                info.duration_ms,
            ],
        )?;

        self.committed = true;
        Ok(info)
    }
}

impl Drop for StagedUpload {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        self.file.take();
        let _ = fs::remove_file(&self.staging);
        for path in &self.placed {
            let _ = fs::remove_file(path);
        }
    }
}

/// Publishes a local file, reporting `(bytes_done, bytes_total)` as it copies.
pub fn publish_file(
    host: &Host,
    feed: &str,
    path: &Path,
    meta: VideoMetadata,
    thumbnail: Option<&Path>,
    mut progress: impl FnMut(u64, u64),
) -> Result<VideoInfo> {
    let thumbnail = thumbnail.map(fs::read).transpose()?;
    let mut source = fs::File::open(path)?;
    let total = source.metadata()?.len();
    let mut upload = StagedUpload::new(host, feed)?;
    let mut buf = vec![0; CHUNK_SIZE];
    loop {
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        upload.write(&buf[..n])?;
        progress(upload.written(), total);
    }
    upload.commit(host, meta, thumbnail.as_deref())
}

// ---- Queries ----

const SELECT: &str = "SELECT id, feed, meta, mime, size, thumbnail IS NOT NULL, created_at, views, status, status_error, width, height, duration_ms FROM videos";

fn from_row(row: &Row) -> sql::Result<VideoInfo> {
    let meta: String = row.get(2)?;
    Ok(VideoInfo {
        id: row.get(0)?,
        feed: row.get(1)?,
        meta: serde_json::from_str(&meta)
            .map_err(|e| sql::Error::Decode(e.to_string()))?,
        mime: row.get(3)?,
        size: row.get(4)?,
        has_thumbnail: row.get(5)?,
        created_at: row.get(6)?,
        views: row.get(7)?,
        status: VideoStatus::parse(&row.get::<_, String>(8)?),
        status_error: row.get(9)?,
        dimensions: row.get::<_, Option<u64>>(10)?.zip(row.get::<_, Option<u64>>(11)?),
        duration_ms: row.get(12)?,
    })
}

pub fn get(host: &Host, id: &str) -> Result<Option<VideoInfo>> {
    Ok(host.db.query_row(&format!("{SELECT} WHERE id = ?1"), [id], from_row).optional()?)
}

/// Like [`get`], but a missing video is an error.
pub fn require(host: &Host, id: &str) -> Result<VideoInfo> {
    get(host, id)?.ok_or_else(|| Error::NotFound(format!("video \"{id}\"")))
}

pub fn count(host: &Host) -> Result<u64> {
    Ok(host.db.query_row("SELECT COUNT(*) FROM videos", params![], |row| row.get(0))?)
}

/// Newest first.
pub fn list(host: &Host, feed: &str) -> Result<Vec<VideoInfo>> {
    host.db
        .prepare(&format!("{SELECT} WHERE feed = ?1 ORDER BY created_at DESC, id"))?
        .query_map([feed], from_row)?
        .collect::<sql::Result<_>>()
        .map_err(Into::into)
}

/// A page of a feed's videos, newest first, and where the next page starts if there is one.
/// `limit` is clamped to [`api::videos::MAX_PAGE`]. `after` is a position an earlier page gave.
pub fn page(host: &Host, feed: &str, limit: usize, after: Option<&str>) -> Result<VideoPage> {
    let limit = limit.clamp(1, api::videos::MAX_PAGE);
    let after = after
        .map(|cursor| {
            let (created_at, id) = cursor.split_once(':').ok_or_else(|| Error::Invalid("that isn't a position in this list".into()))?;
            let created_at = created_at.parse::<u64>().map_err(|_| Error::Invalid("that isn't a position in this list".into()))?;
            Ok::<_, Error>((created_at, id.to_string()))
        })
        .transpose()?;
    let sql = format!(
        "{SELECT} WHERE feed = ?1 AND (CAST(?2 AS BIGINT) IS NULL OR created_at < ?2 OR (created_at = ?2 AND id < ?3)) ORDER BY created_at DESC, id DESC LIMIT ?4"
    );
    let mut statement = host.db.prepare(&sql)?;
    let (created_at, id) = after.map_or((None, None), |(created_at, id)| (Some(created_at), Some(id)));
    // One extra, to see if there's a next page without another query.
    let mut videos = statement
        .query_map(params![feed, created_at, id, limit + 1], from_row)?
        .collect::<sql::Result<Vec<_>>>()?;
    let next = (videos.len() > limit).then(|| {
        videos.truncate(limit);
        let last = videos.last().expect("limit is at least 1");
        format!("{}:{}", last.created_at, last.id)
    });
    Ok(VideoPage { videos, next })
}

/// Checks what a creator sets on a video: a title, and related videos as srv links.
pub(super) fn validate_metadata(meta: &VideoMetadata) -> Result<()> {
    if meta.title.trim().is_empty() {
        return Err(Error::Invalid("a video needs a title".into()));
    }
    if meta.related.len() > feed_store::MAX_RELATED {
        return Err(Error::Invalid(format!("a video can list at most {} related videos", feed_store::MAX_RELATED)));
    }
    if let Some(bad) = meta.related.iter().find(|r| VideoRef::parse(r).is_err()) {
        return Err(Error::Invalid(format!(
            "\"{bad}\" isn't an srv video link (copy one with \"Copy srv link\": feed URL, then #, then the video's id)"
        )));
    }
    Ok(())
}

pub fn update_metadata(host: &Host, id: &str, meta: VideoMetadata) -> Result<VideoInfo> {
    validate_metadata(&meta)?;
    let updated = host.db.execute(
        "UPDATE videos SET meta = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(&meta)?],
    )?;
    if updated == 0 {
        return Err(Error::NotFound(format!("video \"{id}\"")));
    }
    require(host, id)
}

/// Sets or replaces the video's uploaded thumbnail. An image URL in its metadata stops being
/// used, as with a thumbnail uploaded alongside the video.
pub fn set_thumbnail(host: &Host, id: &str, bytes: &[u8]) -> Result<VideoInfo> {
    let mut meta = require(host, id)?.meta;
    let kind = image::validate(bytes, "thumbnail")?;
    let old = thumbnail_file(host, id)?;
    let rel = image::store(&host.blobs, THUMBNAIL_DIR, id, bytes, kind)?;
    meta.thumbnail = None;
    host.db.execute(
        "UPDATE videos SET thumbnail = ?2, thumbnail_mime = ?3, meta = ?4 WHERE id = ?1",
        params![id, rel, kind.mime, serde_json::to_string(&meta)?],
    )?;
    // A new format means a new file name; the old one is now unused.
    if let Some(old) = old
        && old.key != rel
    {
        host.blobs.delete(&old.key);
    }
    require(host, id)
}

pub fn remove(host: &Host, id: &str) -> Result<()> {
    let files = stored_files(host, "WHERE id = ?1", id)?;
    super::social::remove_for_video(host, id)?;
    if host.db.execute("DELETE FROM videos WHERE id = ?1", [id])? == 0 {
        return Err(Error::NotFound(format!("video \"{id}\"")));
    }
    for file in files {
        host.blobs.delete(&file);
    }
    host.blobs.delete_folder(&transcode::cache_folder(id));
    Ok(())
}

/// The video file to stream. Nothing until it's ready for viewers.
pub fn video_file(host: &Host, id: &str) -> Result<Option<StoredFile>> {
    if get(host, id)?.is_none_or(|video| video.status != VideoStatus::Ready) {
        return Ok(None);
    }
    stored_file(host, "file, mime", id)
}

// ---- Conversion jobs ----

/// A video the daemon has claimed for conversion.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversionJob {
    pub id: String,
    /// The upload, as it's kept.
    pub input_key: String,
    /// The upload on this machine, as ffmpeg only reads local files. See [`fetch_job_input`].
    pub input: PathBuf,
    /// Where to write the converted file. Scratch space: [`finish_job`] moves it into place.
    pub output: PathBuf,
}

/// How long a claim on a video lasts without being renewed. If a converter stops, this is how long
/// until another takes over.
pub const LEASE_SECS: u64 = 120;
/// How often whoever's converting should renew their claim.
pub const LEASE_RENEW_SECS: u64 = 30;
/// How long a conversion run elsewhere can take before it's assumed to have stopped.
pub const LEASE_ELSEWHERE_SECS: u64 = 24 * 60 * 60;

/// Videos waiting for someone to convert them, or whose converter seems to have stopped.
const CLAIMABLE: &str = "(status = 'pending' OR (status = 'processing' AND COALESCE(lease_until, 0) < ?1))";

/// Whether any video can be claimed.
pub fn has_pending_jobs(host: &Host) -> Result<bool> {
    Ok(host.db.query_row(&format!("SELECT EXISTS (SELECT 1 FROM videos WHERE {CLAIMABLE})"), [unix_now()], |row| row.get(0))?)
}

/// Takes the oldest video that needs converting, for this caller alone. Any number of processes can
/// do this at once, and they need to keep calling [`renew_job`] until they're done.
pub fn claim_next_job(host: &Host) -> Result<Option<ConversionJob>> {
    // The condition is repeated as this can wait for another process claiming the same row, and
    // then the subquery isn't run again, but the outer condition is checked again.
    let now = unix_now();
    let claimed: Option<(String, String)> = host
        .db
        .query_row(
            &format!(
                "UPDATE videos SET status = 'processing', lease_until = ?2
                 WHERE id = (SELECT id FROM videos WHERE {CLAIMABLE} ORDER BY created_at, id LIMIT 1) AND {CLAIMABLE}
                 RETURNING id, file"
            ),
            params![now, now + LEASE_SECS],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((id, file)) = claimed else { return Ok(None) };
    let staging = dirs::ensure_dir(host.data_dir().join(STAGING_DIR))?;
    Ok(Some(ConversionJob {
        output: staging.join(format!("{id}.master.mp4")),
        input: host.blobs.local_path(&file).unwrap_or_else(|| staging.join(format!("{id}.input"))),
        input_key: file,
        id,
    }))
}

/// Puts the upload where ffmpeg can read it, if it isn't there already.
pub fn fetch_job_input(host: &Host, job: &ConversionJob) -> Result<()> {
    if host.blobs.is_remote() {
        host.blobs.fetch_to(&job.input_key, &job.input)?;
    }
    Ok(())
}

/// Keeps a claim going. A conversion can take hours, and should only be taken over if it's stopped.
pub fn renew_job(host: &Host, job: &ConversionJob) -> Result<()> {
    host.db.execute(
        "UPDATE videos SET lease_until = ?2 WHERE id = ?1 AND status = 'processing'",
        params![job.id, unix_now() + LEASE_SECS],
    )?;
    Ok(())
}

/// Moves a converted file into place and releases the video to viewers. If the video was
/// removed in the meantime, the file is discarded instead.
pub fn finish_job(host: &Host, job: &ConversionJob, info: &transcode::MediaInfo) -> Result<()> {
    let key = master_key(&job.id);
    let size = fs::metadata(&job.output)?.len();
    host.blobs.put_file(&key, &job.output, "video/mp4")?;
    record_converted(host, &job.id, &job.input_key, size, info)
}

/// Where a video's converted file is kept.
pub fn master_key(id: &str) -> String {
    format!("{VIDEO_DIR}/{id}.mp4")
}

/// Publishes a video, once its converted file is at [`master_key`], and removes the upload.
pub fn record_converted(host: &Host, id: &str, input_key: &str, size: u64, info: &transcode::MediaInfo) -> Result<()> {
    let key = master_key(id);
    let updated = host.db.execute(
        "UPDATE videos SET status = 'ready', status_error = NULL, file = ?2, mime = 'video/mp4', size = ?3,
             width = ?4, height = ?5, duration_ms = ?6
         WHERE id = ?1",
        params![id, key, size, info.width, info.height, info.duration_ms],
    )?;
    if updated == 0 {
        // It was deleted while being converted.
        host.blobs.delete(&key);
        host.blobs.delete_folder(&transcode::cache_folder(id));
    } else if input_key != key {
        host.blobs.delete(input_key);
    }
    Ok(())
}

/// Claims a video for a conversion run somewhere else, returning where its upload is, if it's still
/// waiting. That can take hours, with nothing to renew the claim: `LEASE_ELSEWHERE_SECS` is the most
/// it's allowed.
pub fn claim_for_elsewhere(host: &Host, id: &str) -> Result<Option<String>> {
    Ok(host
        .db
        .query_row(
            &format!("UPDATE videos SET status = 'processing', lease_until = ?2 WHERE id = ?3 AND {CLAIMABLE} RETURNING file"),
            params![unix_now(), unix_now() + LEASE_ELSEWHERE_SECS, id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Lets go of a video without having converted it, so it can be tried again soon.
pub fn release_claim(host: &Host, id: &str) -> Result<()> {
    host.db.execute("UPDATE videos SET lease_until = 0 WHERE id = ?1 AND status = 'processing'", [id])?;
    Ok(())
}

/// Videos that nothing's converting, as when starting one failed, for trying again.
pub fn claimable_ids(host: &Host) -> Result<Vec<String>> {
    let mut query = host.db.prepare(&format!("SELECT id FROM videos WHERE {CLAIMABLE} ORDER BY created_at, id LIMIT 100"))?;
    Ok(query.query_map([unix_now()], |row| row.get(0))?.collect::<sql::Result<_>>()?)
}

/// Marks a video as not convertible, by its id.
pub fn fail_by_id(host: &Host, id: &str, error: &str) -> Result<()> {
    host.db.execute("UPDATE videos SET status = 'failed', status_error = ?2 WHERE id = ?1", params![id, error])?;
    Ok(())
}

/// Records that a video can't be converted. Its upload stays so its owner can see what
/// happened, and is deleted along with the video.
pub fn fail_job(host: &Host, job: &ConversionJob, error: &str) -> Result<()> {
    host.db.execute("UPDATE videos SET status = 'failed', status_error = ?2 WHERE id = ?1", params![job.id, error])?;
    Ok(())
}

/// The uploaded thumbnail, if the video has one.
pub fn thumbnail_file(host: &Host, id: &str) -> Result<Option<StoredFile>> {
    stored_file(host, "thumbnail, thumbnail_mime", id)
}

fn stored_file(host: &Host, columns: &str, id: &str) -> Result<Option<StoredFile>> {
    let row: Option<(Option<String>, Option<String>)> = host
        .db
        .query_row(&format!("SELECT {columns} FROM videos WHERE id = ?1"), [id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    Ok(match row {
        Some((Some(key), Some(mime))) => Some(StoredFile { key, mime }),
        _ => None,
    })
}

/// Every file belonging to videos matching `filter`, for deleting them.
fn stored_files(host: &Host, filter: &str, param: &str) -> Result<Vec<String>> {
    let mut stmt = host.db.prepare(&format!("SELECT file, thumbnail FROM videos {filter}"))?;
    let rows = stmt.query_map([param], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))?;
    let mut files = Vec::new();
    for row in rows {
        let (file, thumbnail) = row?;
        files.push(file);
        files.extend(thumbnail);
    }
    Ok(files)
}

pub(super) fn files_in_feed(host: &Host, feed: &str) -> Result<Vec<String>> {
    stored_files(host, "WHERE feed = ?1", feed)
}

/// The segment cache directory of each of a feed's videos.
pub(super) fn caches_in_feed(host: &Host, feed: &str) -> Result<Vec<String>> {
    Ok(list(host, feed)?.iter().map(|video| transcode::cache_folder(&video.id)).collect())
}

/// A feed's videos as RSS posts, with URLs built from the current `public_url`. `token` is
/// added where a viewer of an `access` feed needs it (see `feed_store::render_for`).
pub(super) fn posts(host: &Host, feed: &str, access: Access, token: Option<&str>) -> Result<Vec<VideoPost>> {
    let base = &host.config.public_url;
    let thumbnail_token = token.filter(|_| access == Access::Private);
    let api_url = |route: &str, id: &str| {
        feed_store::with_token(format!("{}{}", base.trim_end_matches('/'), api::path(route, "{id}", id)), token)
    };
    Ok(list(host, feed)?
        .into_iter()
        .filter(|video| video.status == VideoStatus::Ready)
        .map(|video| {
            let scalable = host.config.transcode.enabled && !video.scalable_to().is_empty();
            let mut meta = video.meta;
            if video.has_thumbnail {
                meta.thumbnail = Some(feed_store::with_token(protocol::thumbnail_url(base, &video.id), thumbnail_token));
            }
            // The master goes first: a client that only plays one source can always play it.
            let mut src_set = vec![VideoSource {
                url: feed_store::with_token(protocol::stream_url(base, &video.id), token),
                mime: video.mime,
                dimensions: video.dimensions,
            }];
            if scalable {
                src_set.push(VideoSource {
                    url: feed_store::with_token(protocol::hls_url(base, &video.id), token),
                    mime: protocol::HLS_MIME.into(),
                    dimensions: None,
                });
            }
            VideoPost {
                src_set,
                comment_url: Some(api_url(social::COMMENTS, &video.id)),
                rating_url: Some(api_url(social::RATING, &video.id)),
                views_url: Some(api_url(social::VIEWS, &video.id)),
                guid: Some(video.id),
                published: Some(video.created_at),
                meta,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{account::tests::sample as sample_account, host::feed_store::tests::fields};

    /// A minimal MP4 header followed by filler.
    fn mp4(len: usize) -> Vec<u8> {
        let mut bytes = b"\0\0\0\x18ftypisom\0\0\0\0".to_vec();
        bytes.resize(len, 7);
        bytes
    }
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest-of-png";

    fn host_with_feeds(slugs: &[&str]) -> (Host, tempfile::TempDir) {
        let (host, dir) = Host::for_test();
        let owner = sample_account();
        for slug in slugs {
            feed_store::create(&host, slug, &owner.public_key(), fields(slug)).unwrap();
        }
        (host, dir)
    }

    fn meta(title: &str) -> VideoMetadata {
        VideoMetadata { title: title.into(), tags: vec!["t".into()], ..Default::default() }
    }

    fn upload(host: &Host, feed: &str, bytes: &[u8], thumbnail: Option<&[u8]>) -> Result<VideoInfo> {
        let mut up = StagedUpload::new(host, feed)?;
        for chunk in bytes.chunks(10) {
            up.write(chunk)?;
        }
        up.commit(host, meta("Video"), thumbnail)
    }

    /// Every file under the data dir, relative to it.
    fn files(host: &Host) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, root, out);
                } else {
                    // With the same separators everywhere, to compare with what's expected.
                    out.push(path.strip_prefix(root).unwrap().display().to_string().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        walk(host.data_dir(), host.data_dir(), &mut out);
        out.sort();
        out
    }

    #[test]
    fn sniffs_videos() {
        assert_eq!(sniff_video(&mp4(64)).unwrap().mime, "video/mp4");
        assert_eq!(sniff_video(b"\0\0\0\x14ftypqt  \0\0").unwrap().ext, "mov");
        assert_eq!(sniff_video(b"\x1A\x45\xDF\xA3\x9f\x42\x82\x84webm").unwrap().mime, "video/webm");
        assert_eq!(sniff_video(b"\x1A\x45\xDF\xA3\x9f\x42\x82\x88matroska").unwrap().ext, "mkv");
        assert_eq!(sniff_video(b"just some text, definitely not a video file at all"), None);
    }

    #[test]
    fn thumbnails_can_be_added_and_replaced() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let mut with_url = meta("Video");
        with_url.thumbnail = Some("https://elsewhere.example/t.png".into());
        let mut up = StagedUpload::new(&host, "cats").unwrap();
        up.write(&mp4(1000)).unwrap();
        let video = up.commit(&host, with_url, None).unwrap();
        assert!(!video.has_thumbnail);

        let added = set_thumbnail(&host, &video.id, PNG).unwrap();
        assert!(added.has_thumbnail);
        assert_eq!(added.meta.thumbnail, None);
        assert_eq!(thumbnail_file(&host, &video.id).unwrap().unwrap().mime, "image/png");

        // Another format replaces the old file rather than leaving it behind.
        set_thumbnail(&host, &video.id, b"\xFF\xD8\xFF\xE0rest").unwrap();
        assert_eq!(thumbnail_file(&host, &video.id).unwrap().unwrap().mime, "image/jpeg");
        assert!(!files(&host).contains(&format!("thumbnails/{}.png", video.id)));
        assert!(files(&host).contains(&format!("thumbnails/{}.jpg", video.id)));

        assert!(set_thumbnail(&host, &video.id, b"not an image").is_err());
        assert_eq!(thumbnail_file(&host, &video.id).unwrap().unwrap().mime, "image/jpeg");
        assert!(matches!(set_thumbnail(&host, "nope", PNG), Err(Error::NotFound(_))));
    }

    #[test]
    fn commit_publishes_everything() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let video = upload(&host, "cats", &mp4(1000), Some(PNG)).unwrap();

        assert_eq!((video.size, video.mime.as_str(), video.has_thumbnail), (1000, "video/mp4", true));
        assert_eq!(get(&host, &video.id).unwrap(), Some(video.clone()));
        assert_eq!(
            files(&host),
            [format!("thumbnails/{}.png", video.id), format!("videos/{}.mp4", video.id)]
        );
        let served = video_file(&host, &video.id).unwrap().unwrap();
        assert_eq!(fs::read(host.blobs.local_path(&served.key).unwrap()).unwrap(), mp4(1000));
        assert_eq!(thumbnail_file(&host, &video.id).unwrap().unwrap().mime, "image/png");

        let feed = feed_store::render(&host, "cats").unwrap();
        let post = &feed.videos[0];
        assert_eq!(post.guid.as_deref(), Some(video.id.as_str()));
        assert_eq!(post.src_set[0].url, format!("https://host.example/stream/{}", video.id));
        assert_eq!(post.meta.thumbnail, Some(format!("https://host.example/thumbnail/{}", video.id)));
        assert_eq!(post.comment_url, Some(format!("https://host.example/api/v1/videos/{}/comments", video.id)));
        assert_eq!(post.rating_url, Some(format!("https://host.example/api/v1/videos/{}/rating", video.id)));
        assert_eq!(post.views_url, Some(format!("https://host.example/api/v1/videos/{}/views", video.id)));
    }

    #[test]
    fn unconverted_videos_stay_out_of_sight() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let video = upload(&host, "cats", &mp4(100), None).unwrap();
        host.db.execute("UPDATE videos SET status = 'pending' WHERE id = ?1", [&video.id]).unwrap();

        assert!(feed_store::render(&host, "cats").unwrap().videos.is_empty());
        assert_eq!(video_file(&host, &video.id).unwrap(), None);
        assert_eq!(list(&host, "cats").unwrap()[0].status, VideoStatus::Pending); // its owner still sees it

        let job = claim_next_job(&host).unwrap().unwrap();
        assert_eq!(job.id, video.id);
        assert_eq!(claim_next_job(&host).unwrap(), None);
        assert_eq!(get(&host, &video.id).unwrap().unwrap().status, VideoStatus::Processing);
        host.db.execute("UPDATE videos SET lease_until = 1", params![]).unwrap(); // its converter stopped
        assert_eq!(claim_next_job(&host).unwrap(), Some(job.clone()));

        fail_job(&host, &job, "no good").unwrap();
        let failed = get(&host, &video.id).unwrap().unwrap();
        assert_eq!((failed.status, failed.status_error.as_deref()), (VideoStatus::Failed, Some("no good")));
        assert_eq!(video_file(&host, &video.id).unwrap(), None);
        assert_eq!(claim_next_job(&host).unwrap(), None);
    }

    #[test]
    fn finishing_a_job_replaces_the_upload() {
        let (mut host, _dir) = host_with_feeds(&["cats"]);
        let video = upload(&host, "cats", &mp4(100), None).unwrap();
        // As if this had been a WebM upload.
        let webm = format!("videos/{}.webm", video.id);
        fs::rename(host.data_dir().join(format!("videos/{}.mp4", video.id)), host.data_dir().join(&webm)).unwrap();
        host.db.execute("UPDATE videos SET status = 'pending', mime = 'video/webm', file = ?2 WHERE id = ?1", [&video.id, &webm]).unwrap();

        let job = claim_next_job(&host).unwrap().unwrap();
        fs::write(&job.output, b"converted").unwrap();
        let info = transcode::MediaInfo {
            width: 1280,
            height: 720,
            duration_ms: 7000,
            video_codec: "h264".into(),
            pixel_format: "yuv420p".into(),
            audio_codec: None,
            container: "mp4".into(),
        };
        finish_job(&host, &job, &info).unwrap();

        assert_eq!(files(&host), [format!("videos/{}.mp4", video.id)]);
        let done = get(&host, &video.id).unwrap().unwrap();
        assert_eq!((done.status, done.mime.as_str(), done.size), (VideoStatus::Ready, "video/mp4", 9));
        host.config.transcode.enabled = true;
        let feed = feed_store::render(&host, "cats").unwrap();
        let sources = &feed.videos[0].src_set;
        assert_eq!(sources[0].dimensions, Some((1280, 720)));
        assert_eq!(sources[1].url, format!("https://host.example/stream/{}/hls", video.id));
        assert!(sources[1].is_dynamic());
    }

    #[test]
    fn finishing_a_removed_video_discards_the_result() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let video = upload(&host, "cats", &mp4(100), None).unwrap();
        host.db.execute("UPDATE videos SET status = 'pending' WHERE id = ?1", [&video.id]).unwrap();
        let job = claim_next_job(&host).unwrap().unwrap();
        remove(&host, &video.id).unwrap();
        fs::write(&job.output, b"converted").unwrap();
        let info = transcode::MediaInfo {
            width: 1,
            height: 1,
            duration_ms: 1,
            video_codec: String::new(),
            pixel_format: String::new(),
            audio_codec: None,
            container: String::new(),
        };
        finish_job(&host, &job, &info).unwrap();
        assert_eq!(files(&host), Vec::<String>::new());
    }

    #[test]
    fn removing_a_video_clears_its_cached_segments() {
        let (host, _dir) = host_with_feeds(&["a", "b"]);
        let (first, second) = (upload(&host, "a", &mp4(100), None).unwrap(), upload(&host, "b", &mp4(100), None).unwrap());
        for id in [&first.id, &second.id] {
            let segment = transcode::segment_path(host.data_dir(), id, 720, 0);
            fs::create_dir_all(segment.parent().unwrap()).unwrap();
            fs::write(segment, b"ts").unwrap();
        }
        remove(&host, &first.id).unwrap();
        feed_store::remove(&host, "b").unwrap();
        assert_eq!(files(&host), Vec::<String>::new());
    }

    #[test]
    fn rejects_non_video_early() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let mut up = StagedUpload::new(&host, "cats").unwrap();
        assert!(matches!(up.write(&[b'x'; 100]), Err(Error::Invalid(_))));
    }

    #[test]
    fn rejects_short_non_video_at_commit() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        assert!(matches!(upload(&host, "cats", b"tiny", None), Err(Error::Invalid(_))));
        assert_eq!(files(&host), Vec::<String>::new());
    }

    #[test]
    fn enforces_size_limit() {
        let (mut host, _dir) = host_with_feeds(&["cats"]);
        host.config.max_upload_bytes = 100;
        assert!(matches!(upload(&host, "cats", &mp4(101), None), Err(Error::Invalid(_))));
        assert_eq!(files(&host), Vec::<String>::new());
    }

    #[test]
    fn dropping_an_upload_cleans_up() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let mut up = StagedUpload::new(&host, "cats").unwrap();
        up.write(&mp4(500)).unwrap();
        assert_eq!(files(&host).len(), 1); // the staging file
        drop(up);
        assert_eq!(files(&host), Vec::<String>::new());
    }

    #[test]
    fn failed_commit_cleans_up() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        // A bad thumbnail fails after validation of the video.
        assert!(upload(&host, "cats", &mp4(500), Some(b"not an image")).is_err());
        // A DB failure after files are placed: the feed vanishes mid-upload.
        let mut up = StagedUpload::new(&host, "cats").unwrap();
        up.write(&mp4(500)).unwrap();
        feed_store::remove(&host, "cats").unwrap();
        assert!(up.commit(&host, meta("V"), Some(PNG)).is_err());

        assert_eq!(files(&host), Vec::<String>::new());
    }

    /// Aurora DSQL refuses a transaction changing over 3,000 rows, so nothing here can need one.
    /// Each statement stands alone, so this checks none of them reach that many.
    #[test]
    fn removing_a_feed_stays_within_transaction_limits() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let mut staged = StagedUpload::new(&host, "cats").unwrap();
        staged.write(&mp4(100)).unwrap();
        let video = staged.commit(&host, meta("Popular"), None).unwrap();
        let mut places = Vec::new();
        for i in 0..7000 {
            places.push(format!("('r{i}', '{id}', 'rater', NULL, 1, 'a', 'k', 's{i}')", id = video.id));
        }
        let many = |table: &str, rows: &[String]| {
            for chunk in rows.chunks(500) {
                host.db.execute(&format!("INSERT INTO {table} VALUES {}", chunk.join(", ")), params![]).unwrap();
            }
        };
        host.db
            .execute("INSERT INTO commenters (fingerprint, public_key, name, name_at) VALUES ('author', 'k', 'n', 1)", params![])
            .unwrap();
        let comments: Vec<String> = (0..3500)
            .map(|i| format!("('c{i}', '{id}', 'author', 'n', 'b', 'a', 1, 's{i}')", id = video.id))
            .collect();
        for chunk in comments.chunks(500) {
            host.db
                .execute(&format!("INSERT INTO comments (id, video, author, signed_name, body, audience, created_at, signature) VALUES {}", chunk.join(", ")), params![])
                .unwrap();
        }
        let ratings: Vec<String> = (0..3500).map(|i| format!("('{id}', 'r{i}', 1, 1, 'a', 'k', 's')", id = video.id)).collect();
        many("ratings", &ratings);
        let comment_ratings: Vec<String> = (0..3500).map(|i| format!("('c{i}', 'r{i}', 1, 1, 'a', 'k', 's')")).collect();
        many("comment_ratings", &comment_ratings);

        feed_store::remove(&host, "cats").unwrap();
        for table in ["comments", "ratings", "comment_ratings", "videos", "feeds"] {
            let left: i64 = host.db.query_row(&format!("SELECT COUNT(*) FROM {table}"), params![], |r| r.get(0)).unwrap();
            assert_eq!(left, 0, "{table}");
        }
        assert!(super::sql::BATCH_ROWS < 3000);
    }

    #[test]
    fn listing_in_pages() {
        let (host, _dir) = host_with_feeds(&["cats", "dogs"]);
        let upload = |feed: &str, title: &str, at: u64| {
            let mut staged = StagedUpload::new(&host, feed).unwrap();
            staged.write(&mp4(100)).unwrap();
            let info = staged.commit(&host, meta(title), None).unwrap();
            host.db.execute("UPDATE videos SET created_at = ?2 WHERE id = ?1", params![info.id, at]).unwrap();
            info.id
        };
        // Some at the same moment, which paging mustn't skip or repeat.
        let mut ids: Vec<String> = (0..7).map(|i| upload("cats", &format!("v{i}"), i / 3)).collect();
        upload("dogs", "other", 1);

        // How videos at the same moment sort is up to the database, and can even depend on how
        // it's set up, so what matters is that paging agrees with it, whatever it is.
        let everything = page(&host, "cats", 200, None).unwrap().videos;
        assert!(everything.windows(2).all(|pair| pair[0].created_at >= pair[1].created_at), "newest first");
        let in_order: Vec<String> = everything.into_iter().map(|v| v.id).collect();

        let (mut seen, mut after, mut pages) = (Vec::new(), None::<String>, 0);
        loop {
            let page = page(&host, "cats", 3, after.as_deref()).unwrap();
            assert!(page.videos.len() <= 3);
            seen.extend(page.videos.into_iter().map(|v| v.id));
            pages += 1;
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        assert_eq!((&seen, pages), (&in_order, 3), "nothing skipped or repeated");
        let mut found = seen;
        found.sort();
        ids.sort();
        assert_eq!(found, ids, "only this feed's videos");

        // Limits are clamped, and nonsense is refused.
        assert_eq!(page(&host, "cats", 0, None).unwrap().videos.len(), 1);
        for bad in ["nonsense", "x:y"] {
            assert!(matches!(page(&host, "cats", 3, Some(bad)), Err(Error::Invalid(_))), "{bad}");
        }
        assert!(page(&host, "cats", 10, None).unwrap().next.is_none());
    }

    #[test]
    fn uploads_need_an_existing_feed() {
        let (host, _dir) = host_with_feeds(&[]);
        assert!(matches!(StagedUpload::new(&host, "nope"), Err(Error::NotFound(_))));
    }

    #[test]
    fn feeds_are_isolated() {
        let (host, _dir) = host_with_feeds(&["a", "b"]);
        let video = upload(&host, "b", &mp4(100), None).unwrap();
        assert!(list(&host, "a").unwrap().is_empty());
        assert_eq!(list(&host, "b").unwrap(), vec![video]);
        assert!(feed_store::render(&host, "a").unwrap().videos.is_empty());
    }

    #[test]
    fn update_and_remove() {
        let (host, _dir) = host_with_feeds(&["cats"]);
        let video = upload(&host, "cats", &mp4(100), Some(PNG)).unwrap();

        let linked = VideoMetadata { related: vec!["https://other.example/feeds/b.xml#xyz".into()], ..meta("Linked") };
        assert_eq!(update_metadata(&host, &video.id, linked).unwrap().meta.related.len(), 1);
        let youtube = VideoMetadata { related: vec!["https://youtube.com/watch?v=abc".into()], ..meta("Bad") };
        assert!(matches!(update_metadata(&host, &video.id, youtube), Err(Error::Invalid(_))));
        let updated = update_metadata(&host, &video.id, meta("Renamed")).unwrap();
        assert_eq!(updated.meta.title, "Renamed");
        assert!(update_metadata(&host, &video.id, meta("")).is_err());

        remove(&host, &video.id).unwrap();
        assert_eq!(get(&host, &video.id).unwrap(), None);
        assert_eq!(files(&host), Vec::<String>::new());
        assert!(matches!(remove(&host, &video.id), Err(Error::NotFound(_))));
    }

    #[test]
    fn removing_a_feed_removes_its_videos() {
        let (host, _dir) = host_with_feeds(&["a", "b"]);
        upload(&host, "a", &mp4(100), Some(PNG)).unwrap();
        let kept = upload(&host, "b", &mp4(100), None).unwrap();
        feed_store::remove(&host, "a").unwrap();
        assert_eq!(files(&host), [format!("videos/{}.mp4", kept.id)]);
    }

    #[test]
    fn publishes_local_files_with_progress() {
        let (host, dir) = host_with_feeds(&["cats"]);
        let source = dir.path().join("in.mp4");
        fs::write(&source, mp4(1234)).unwrap();
        let mut reports = Vec::new();
        let video = publish_file(&host, "cats", &source, meta("V"), None, |done, total| reports.push((done, total))).unwrap();
        assert_eq!(video.size, 1234);
        assert_eq!(reports.last(), Some(&(1234, 1234)));
    }
}
