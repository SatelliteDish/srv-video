//! Videos saved to this computer to watch later, even offline.
//!
//! Each is a file in the `downloads` directory plus a row here. Files are named after a hash,
//! never anything from the feed, which is untrusted. They're written to a `.part` file first,
//! so one that's cut off or cancelled never shows up as a download.
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

use super::{fetch, open_db};
use crate::{
    Error, Result,
    dirs::{self, Role},
    feed::{VideoMetadata, VideoPost, reference::is_web_url},
    unix_now,
};

pub(super) const SCHEMA_V1: &str = "
    CREATE TABLE downloads (
        id         TEXT PRIMARY KEY,  -- see id_for
        feed_url   TEXT NOT NULL,
        feed_title TEXT NOT NULL,
        guid       TEXT,
        meta       TEXT NOT NULL,     -- VideoMetadata as JSON
        file       TEXT NOT NULL,     -- name in the downloads directory
        mime       TEXT NOT NULL,
        thumbnail  TEXT,              -- name in the downloads directory
        size       INTEGER NOT NULL,
        created_at INTEGER NOT NULL
    );
";

const DIR: &str = "downloads";
const PART_EXTENSION: &str = "part";

/// A video can take hours to download, so unlike feeds this only limits how long the host may
/// go quiet.
fn http() -> &'static reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .expect("default TLS backend loads")
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub id: String,
    pub feed_url: String,
    pub feed_title: String,
    pub guid: Option<String>,
    pub meta: VideoMetadata,
    pub path: PathBuf,
    pub mime: String,
    pub thumbnail: Option<PathBuf>,
    pub size: u64,
    pub created_at: u64,
}

/// A video to download.
#[derive(Debug, Clone)]
pub struct Request {
    pub feed_url: String,
    pub feed_title: String,
    pub post: VideoPost,
}

/// Identifies a post across sessions. Falls back on its address, without the query as that
/// can hold an access token, which changes.
pub fn id_for(feed_url: &str, post: &VideoPost) -> String {
    let fallback = || post.src_set.first().map(|s| s.url.split('?').next().unwrap_or_default());
    let key = post.guid.as_deref().or_else(fallback).unwrap_or_default();
    blake3::hash(format!("{feed_url}\n{key}").as_bytes()).to_hex().to_string()
}

fn directory() -> Result<PathBuf> {
    dirs::ensure_dir(dirs::data_dir(Role::Watch)?.join(DIR))
}

/// The directory downloads are saved in.
pub fn folder() -> Result<PathBuf> {
    directory()
}

/// What to name a video of type `mime`. Only a few known types, since the type comes from the
/// feed and this ends up in a file name.
fn extension(mime: &str) -> &'static str {
    match mime {
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/quicktime" => "mov",
        _ => "video",
    }
}

/// Deletes a file when dropped, unless told to keep it.
struct PartFile(Option<PathBuf>);

impl Drop for PartFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Saves the video in `dir`, reporting bytes received and the total, if known. Dropping this
/// future stops the download and removes what it wrote. Returns the file's name and size.
async fn save_video(dir: &Path, id: &str, url: &str, mime: &str, mut on_progress: impl FnMut(u64, Option<u64>)) -> Result<(String, u64)> {
    if !is_web_url(url) {
        return Err(Error::Invalid(format!("not a web URL: {url}")));
    }
    let response = http().get(url).send().await?;
    match response.status().as_u16() {
        401 => return Err(Error::Unauthorized("this video is for members, or its link has expired".into())),
        403 => return Err(Error::Forbidden("this video isn't available to you".into())),
        _ => {}
    }
    let mut response = response.error_for_status()?;
    let content_type = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !(content_type.starts_with("video/") || content_type.starts_with("application/octet-stream")) {
        return Err(Error::Invalid(format!("the host sent \"{content_type}\" instead of a video")));
    }
    let total = response.content_length();

    let name = format!("{id}.{}", extension(mime));
    let part_path = dir.join(format!("{id}.{PART_EXTENSION}"));
    let mut part = PartFile(Some(part_path.clone()));
    let mut file = fs::File::create(&part_path)?;
    let mut received = 0;
    on_progress(received, total);
    while let Some(chunk) = response.chunk().await? {
        file.write_all(&chunk)?;
        received += chunk.len() as u64;
        on_progress(received, total);
    }
    if total.is_some_and(|total| total != received) {
        return Err(Error::Invalid("the connection was lost before the whole video arrived".into()));
    }
    file.sync_all()?;
    drop(file); // Windows can't rename open files.
    fs::rename(&part_path, dir.join(&name))?;
    part.0 = None;
    Ok((name, received))
}

/// Downloads a video and records it. See [`save_video`] for `on_progress` and cancelling.
pub async fn download(request: Request, on_progress: impl FnMut(u64, Option<u64>)) -> Result<Download> {
    let Request { feed_url, feed_title, post } = request;
    // Scaled versions are made of many pieces, so what's saved is always the full video.
    let source = post.src_set.iter().find(|s| !s.is_dynamic()).ok_or_else(|| Error::Invalid("this post has no video to download".into()))?;
    let id = id_for(&feed_url, &post);
    let dir = directory()?;
    let (file, size) = save_video(&dir, &id, &source.url, &source.mime, on_progress).await?;

    // A thumbnail is nice to have, and isn't worth failing a finished download for.
    let thumbnail = match &post.meta.thumbnail {
        Some(url) => fetch::fetch_image(url).await.ok().and_then(|bytes| {
            let name = format!("{id}.thumbnail");
            fs::write(dir.join(&name), bytes).ok().map(|()| name)
        }),
        None => None,
    };

    let row = Stored { id, feed_url, feed_title, guid: post.guid.clone(), meta: post.meta.clone(), file, mime: source.mime.clone(), thumbnail, size, created_at: unix_now() };
    record(&open_db()?, &row)?;
    row.into_download(&dir)
}

/// A row of the table, with file names rather than paths.
struct Stored {
    id: String,
    feed_url: String,
    feed_title: String,
    guid: Option<String>,
    meta: VideoMetadata,
    file: String,
    mime: String,
    thumbnail: Option<String>,
    size: u64,
    created_at: u64,
}

impl Stored {
    fn from_row(row: &Row) -> rusqlite::Result<Self> {
        let meta: String = row.get(4)?;
        Ok(Self {
            id: row.get(0)?,
            feed_url: row.get(1)?,
            feed_title: row.get(2)?,
            guid: row.get(3)?,
            meta: serde_json::from_str(&meta).map_err(|e| rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e)))?,
            file: row.get(5)?,
            mime: row.get(6)?,
            thumbnail: row.get(7)?,
            size: row.get(8)?,
            created_at: row.get(9)?,
        })
    }

    fn into_download(self, dir: &Path) -> Result<Download> {
        Ok(Download {
            id: self.id,
            feed_url: self.feed_url,
            feed_title: self.feed_title,
            guid: self.guid,
            meta: self.meta,
            path: dir.join(self.file),
            mime: self.mime,
            thumbnail: self.thumbnail.map(|name| dir.join(name)),
            size: self.size,
            created_at: self.created_at,
        })
    }
}

const COLUMNS: &str = "id, feed_url, feed_title, guid, meta, file, mime, thumbnail, size, created_at";

fn record(db: &Connection, row: &Stored) -> Result<()> {
    db.execute(
        &format!("INSERT OR REPLACE INTO downloads ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"),
        params![row.id, row.feed_url, row.feed_title, row.guid, serde_json::to_string(&row.meta)?, row.file, row.mime, row.thumbnail, row.size, row.created_at],
    )?;
    Ok(())
}

fn list_in(db: &Connection, dir: &Path) -> Result<Vec<Download>> {
    let mut statement = db.prepare(&format!("SELECT {COLUMNS} FROM downloads ORDER BY created_at DESC, id"))?;
    let rows = statement.query_map([], Stored::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|row| row.into_download(dir)).collect()
}

/// Every download, newest first.
pub fn list(db: &Connection) -> Result<Vec<Download>> {
    list_in(db, &directory()?)
}

fn remove_in(db: &Connection, dir: &Path, id: &str) -> Result<()> {
    let names: Option<(String, Option<String>)> =
        db.query_row("SELECT file, thumbnail FROM downloads WHERE id = ?1", [id], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
    let Some((file, thumbnail)) = names else { return Ok(()) };
    db.execute("DELETE FROM downloads WHERE id = ?1", [id])?;
    // Already gone is fine: someone may have cleared the folder by hand.
    let _ = fs::remove_file(dir.join(file));
    if let Some(thumbnail) = thumbnail {
        let _ = fs::remove_file(dir.join(thumbnail));
    }
    Ok(())
}

/// Deletes a download and its files.
pub fn remove(db: &Connection, id: &str) -> Result<()> {
    remove_in(db, &directory()?, id)
}

/// Removes what downloads cut off by the app closing left behind. Call before starting any.
pub fn clear_unfinished() -> Result<()> {
    for entry in fs::read_dir(directory()?)?.flatten() {
        if entry.path().extension().is_some_and(|e| e == PART_EXTENSION) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{feed::VideoSource, protocol::HLS_MIME, watch::test_db};
    use std::{io::Read as _, net::TcpListener};

    /// Serves one response per connection, forever, and returns the address.
    fn serve(response: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/video", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 2048]);
                let _ = stream.write_all(&response);
            }
        });
        address
    }

    fn response(status: &str, content_type: &str, claimed_length: usize, body: &[u8]) -> Vec<u8> {
        let mut out = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {claimed_length}\r\nConnection: close\r\n\r\n").into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(future)
    }

    fn save(dir: &Path, url: &str, mime: &str) -> Result<(String, u64)> {
        run(save_video(dir, "abc", url, mime, |_, _| {}))
    }

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn post(guid: Option<&str>, url: &str) -> VideoPost {
        VideoPost {
            guid: guid.map(Into::into),
            meta: VideoMetadata { title: "Clip".into(), ..Default::default() },
            published: None,
            comment_url: None,
            rating_url: None,
            views_url: None,
            src_set: vec![VideoSource { url: url.into(), dimensions: None, mime: "video/mp4".into() }],
        }
    }

    #[test]
    fn saves_the_whole_video_and_reports_progress() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(response("200 OK", "video/mp4", 5, b"hello"));
        let mut seen = Vec::new();
        let saved = run(save_video(dir.path(), "abc", &url, "video/mp4", |received, total| seen.push((received, total)))).unwrap();
        assert_eq!(saved, ("abc.mp4".to_string(), 5));
        assert_eq!(fs::read(dir.path().join("abc.mp4")).unwrap(), b"hello");
        assert_eq!(seen.first(), Some(&(0, Some(5))));
        assert_eq!(seen.last(), Some(&(5, Some(5))));
        assert_eq!(file_names(dir.path()), ["abc.mp4"]);
    }

    #[test]
    fn a_cut_off_download_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(response("200 OK", "video/mp4", 100, b"only some"));
        assert!(save(dir.path(), &url, "video/mp4").is_err());
        assert_eq!(file_names(dir.path()), Vec::<String>::new());
    }

    #[test]
    fn only_saves_videos() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(response("200 OK", "text/html", 6, b"<html>"));
        assert!(matches!(save(dir.path(), &url, "video/mp4"), Err(Error::Invalid(_))));
        let url = serve(response("401 Unauthorized", "text/plain", 0, b""));
        assert!(matches!(save(dir.path(), &url, "video/mp4"), Err(Error::Unauthorized(_))));
        assert!(matches!(save(dir.path(), "file:///etc/passwd", "video/mp4"), Err(Error::Invalid(_))));
        assert_eq!(file_names(dir.path()), Vec::<String>::new());
    }

    #[test]
    fn the_feed_cant_choose_the_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(response("200 OK", "video/mp4", 5, b"hello"));
        let (name, _) = save(dir.path(), &url, "video/../../evil").unwrap();
        assert_eq!(name, "abc.video");
        assert_eq!(file_names(dir.path()), ["abc.video"]);
    }

    #[test]
    fn stopping_a_download_removes_the_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        // Claims more than it sends and then stays open, so the download is still going.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/video", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]);
            stream.write_all(&response("200 OK", "video/mp4", 100, b"some")).unwrap();
            std::thread::sleep(Duration::from_secs(30));
        });
        run(async {
            let saving = save_video(&path, "abc", &url, "video/mp4", |_, _| {});
            let stop = tokio::time::timeout(Duration::from_millis(500), saving).await;
            assert!(stop.is_err(), "should still have been downloading");
        });
        assert_eq!(file_names(dir.path()), Vec::<String>::new());
    }

    #[test]
    fn ids_survive_changing_access_tokens() {
        let (a, b) = (post(None, "https://x/stream/1?access=one"), post(None, "https://x/stream/1?access=two"));
        assert_eq!(id_for("https://x/f.xml", &a), id_for("https://x/f.xml", &b));
        let (a, b) = (post(Some("1"), "https://x/a"), post(Some("1"), "https://x/b"));
        assert_eq!(id_for("https://x/f.xml", &a), id_for("https://x/f.xml", &b));
        assert_ne!(id_for("https://x/f.xml", &a), id_for("https://y/f.xml", &a));
        assert_ne!(id_for("https://x/f.xml", &a), id_for("https://x/f.xml", &post(Some("2"), "https://x/a")));
    }

    #[test]
    fn lists_newest_first_and_removes_files() {
        let db = test_db();
        let dir = tempfile::tempdir().unwrap();
        let row = |id: &str, created_at, thumbnail: Option<&str>| Stored {
            id: id.into(),
            feed_url: "https://x/f.xml".into(),
            feed_title: "F".into(),
            guid: Some(id.into()),
            meta: VideoMetadata { title: id.into(), tags: vec!["t".into()], ..Default::default() },
            file: format!("{id}.mp4"),
            mime: "video/mp4".into(),
            thumbnail: thumbnail.map(Into::into),
            size: 5,
            created_at,
        };
        for (id, at) in [("old", 1), ("new", 2)] {
            fs::write(dir.path().join(format!("{id}.mp4")), b"hello").unwrap();
            fs::write(dir.path().join(format!("{id}.thumbnail")), b"img").unwrap();
            record(&db, &row(id, at, Some(&format!("{id}.thumbnail")))).unwrap();
        }
        let listed = list_in(&db, dir.path()).unwrap();
        assert_eq!(listed.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["new", "old"]);
        assert_eq!(listed[0].path, dir.path().join("new.mp4"));
        assert_eq!(listed[0].meta.tags, ["t"]);

        remove_in(&db, dir.path(), "new").unwrap();
        remove_in(&db, dir.path(), "never existed").unwrap();
        assert_eq!(list_in(&db, dir.path()).unwrap().len(), 1);
        assert_eq!(file_names(dir.path()), ["old.mp4", "old.thumbnail"]);
    }

    #[test]
    fn hls_sources_arent_what_gets_saved() {
        let mut only_hls = post(Some("1"), "https://x/stream/1/hls");
        only_hls.src_set[0].mime = HLS_MIME.into();
        let request = Request { feed_url: "https://x/f.xml".into(), feed_title: "F".into(), post: only_hls };
        assert!(matches!(run(download(request, |_, _| {})), Err(Error::Invalid(_))));
    }
}
