//! Videos this host serves, and the upload pipeline that adds them.
//!
//! Uploads go through [`StagedUpload`]: bytes are written to a staging file and checked as
//! they arrive, then [`StagedUpload::commit`] moves everything into place and records it.
//! An upload that's dropped without committing (cancelled, connection lost, any error)
//! deletes whatever it wrote, so a video is either fully published or not there at all.
use nanoid::nanoid;
use rusqlite::{OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
};

use super::{Host, StoredFile, feed_store, image};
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
        created_at     INTEGER NOT NULL
    );
    CREATE INDEX videos_by_feed ON videos (feed, created_at);
";

const VIDEO_DIR: &str = "videos";
const STAGING_DIR: &str = "videos/.staging";
const THUMBNAIL_DIR: &str = "thumbnails";
/// Chunk size for reading local files into an upload.
pub const CHUNK_SIZE: usize = 8 * 1024 * 1024;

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
}

// ---- Media types ----

#[derive(Debug, Clone, Copy, PartialEq)]
struct Media {
    mime: &'static str,
    ext: &'static str,
}

/// Bytes needed to identify a file. Matroska's doctype sits within the first few dozen.
const SNIFF_LEN: usize = 64;

/// Identifies a video by its magic bytes. Extensions lie; headers don't.
// TODO(transcode): once ffmpeg is in, accept anything it can read and convert it.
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

        // TODO(transcode): produce the configured resolutions/formats here, each a VideoSource.

        let file = self.file.take().expect("file is open until commit");
        file.sync_all()?;
        drop(file); // Windows can't rename open files.

        let video_rel = format!("{VIDEO_DIR}/{}.{}", self.id, media.ext);
        let video_path = self.data_dir.join(&video_rel);
        fs::rename(&self.staging, &video_path)?;
        self.placed.push(video_path);

        let thumbnail_rel = match thumbnail {
            Some((bytes, kind)) => {
                let rel = image::store(&self.data_dir, THUMBNAIL_DIR, &self.id, bytes, kind)?;
                self.placed.push(self.data_dir.join(&rel));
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
        };
        host.db.execute(
            "INSERT INTO videos (id, feed, meta, file, mime, size, thumbnail, thumbnail_mime, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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

const SELECT: &str = "SELECT id, feed, meta, mime, size, thumbnail IS NOT NULL, created_at, views FROM videos";

fn from_row(row: &Row) -> rusqlite::Result<VideoInfo> {
    let meta: String = row.get(2)?;
    Ok(VideoInfo {
        id: row.get(0)?,
        feed: row.get(1)?,
        meta: serde_json::from_str(&meta)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, e.into()))?,
        mime: row.get(3)?,
        size: row.get(4)?,
        has_thumbnail: row.get(5)?,
        created_at: row.get(6)?,
        views: row.get(7)?,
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
    Ok(host.db.query_row("SELECT COUNT(*) FROM videos", [], |row| row.get(0))?)
}

/// Newest first.
pub fn list(host: &Host, feed: &str) -> Result<Vec<VideoInfo>> {
    host.db
        .prepare(&format!("{SELECT} WHERE feed = ?1 ORDER BY created_at DESC, id"))?
        .query_map([feed], from_row)?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
}

/// Checks what a creator sets on a video: a title, and related videos as srv links.
fn validate_metadata(meta: &VideoMetadata) -> Result<()> {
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

pub fn remove(host: &Host, id: &str) -> Result<()> {
    let files = stored_files(host, "WHERE id = ?1", id)?;
    if host.db.execute("DELETE FROM videos WHERE id = ?1", [id])? == 0 {
        return Err(Error::NotFound(format!("video \"{id}\"")));
    }
    for file in files {
        let _ = fs::remove_file(file);
    }
    Ok(())
}

/// The video file to stream.
pub fn video_file(host: &Host, id: &str) -> Result<Option<StoredFile>> {
    stored_file(host, "file, mime", id)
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
        Some((Some(rel), Some(mime))) => Some(StoredFile { path: host.data_dir().join(rel), mime }),
        _ => None,
    })
}

/// Every file belonging to videos matching `filter`, for deleting them.
fn stored_files(host: &Host, filter: &str, param: &str) -> Result<Vec<PathBuf>> {
    let mut stmt = host.db.prepare(&format!("SELECT file, thumbnail FROM videos {filter}"))?;
    let rows = stmt.query_map([param], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))?;
    let mut files = Vec::new();
    for row in rows {
        let (file, thumbnail) = row?;
        files.push(host.data_dir().join(file));
        files.extend(thumbnail.map(|t| host.data_dir().join(t)));
    }
    Ok(files)
}

pub(super) fn files_in_feed(host: &Host, feed: &str) -> Result<Vec<PathBuf>> {
    stored_files(host, "WHERE feed = ?1", feed)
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
        .map(|video| {
            let mut meta = video.meta;
            if video.has_thumbnail {
                meta.thumbnail = Some(feed_store::with_token(protocol::thumbnail_url(base, &video.id), thumbnail_token));
            }
            VideoPost {
                src_set: vec![VideoSource {
                    url: feed_store::with_token(protocol::stream_url(base, &video.id), token),
                    mime: video.mime,
                    dimensions: None,
                }],
                comment_url: Some(api_url(social::COMMENTS, &video.id)),
                rating_url: Some(api_url(social::RATING, &video.id)),
                views_url: Some(api_url(social::VIEWS, &video.id)),
                guid: Some(video.id),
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
                    out.push(path.strip_prefix(root).unwrap().display().to_string());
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
        assert_eq!(fs::read(served.path).unwrap(), mp4(1000));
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
