//! Uploads in progress, which arrive in parts so that an interrupted one can carry on.
//!
//! A session reserves one staging file, and each part is written at its own offset, so parts can
//! arrive in any order and be retried. Nothing is visible to viewers until [`complete`] turns the
//! finished file into a video. Sessions left unfinished are removed by [`sweep`].
use nanoid::nanoid;
use super::sql::{self, Optional as _, params};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read as _, path::PathBuf};

use super::{Host, blob::Blobs, feed_store, video};
use crate::{Error, Result, dirs, feed::VideoMetadata, unix_now};

pub(super) const SCHEMA_V1: &str = "
    CREATE TABLE uploads (
        id         TEXT PRIMARY KEY,   -- becomes the video's id
        feed       TEXT NOT NULL REFERENCES feeds (slug) ON DELETE CASCADE,
        meta       TEXT NOT NULL,      -- VideoMetadata as JSON
        size       INTEGER NOT NULL,
        part_size  INTEGER NOT NULL,
        part_key   TEXT NOT NULL,      -- lets a part's URL work without a login
        expires_at INTEGER NOT NULL
    );
    CREATE TABLE upload_parts (
        upload TEXT NOT NULL REFERENCES uploads (id) ON DELETE CASCADE,
        number INTEGER NOT NULL,
        etag   TEXT NOT NULL,
        PRIMARY KEY (upload, number)
    );
";

/// What identifies this upload to object storage, for a host using it. Once it's been put together
/// there, but found not to be a video, this is cleared, and all that's left is to give up.
pub(super) const SCHEMA_V2: &str = "
    ALTER TABLE uploads ADD COLUMN store_id TEXT;
";

/// How big parts usually are. Large enough that object stores accept it, which want at least
/// 5 MiB, and small enough for a phone to hold one in memory while sending it.
const PART_BYTES: u64 = 16 * 1024 * 1024;
/// The most parts an upload can have, which is also the limit on object stores.
pub const MAX_PARTS: u64 = 10_000;
/// How long an unfinished upload is kept.
const LIFETIME_SECS: u64 = 7 * 24 * 60 * 60;
/// How long a link to send a part to lasts, on object storage. Clients ask again as they need them.
#[cfg(feature = "s3")]
const PART_URL_LIFETIME: std::time::Duration = std::time::Duration::from_secs(60 * 60);
const STAGING_DIR: &str = "videos/.staging";
const FILE_EXTENSION: &str = "upload";

/// An upload in progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UploadSession {
    pub id: String,
    pub feed: String,
    pub size: u64,
    /// The size of every part except the last, which is whatever's left.
    pub part_size: u64,
    pub part_count: u64,
    pub expires_at: u64,
    /// The parts received so far.
    pub parts: Vec<UploadedPart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadedPart {
    pub number: u64,
    /// As the host returned it when the part was sent.
    pub etag: String,
}

/// Where to send a part. See [`part_urls`].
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

/// Where a part goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartTarget {
    pub path: PathBuf,
    pub offset: u64,
    pub size: u64,
}

/// Removes what's kept for an upload that's been given up on, wherever that is.
fn discard_files(host: &Host, id: &str) -> Result<()> {
    #[cfg(feature = "s3")]
    if let Blobs::S3(store) = &host.blobs {
        let store_id: Option<String> = host.db.query_row("SELECT store_id FROM uploads WHERE id = ?1", [id], |row| row.get(0)).optional()?.flatten();
        let key = remote_key(id);
        match store_id {
            Some(store_id) => {
                let _ = store.abort_parts(&key, &store_id);
            }
            None => store.delete(&key)?,
        }
        return Ok(());
    }
    let _ = fs::remove_file(file_for(host, id));
    Ok(())
}

/// Where an upload's kept in object storage. Its type isn't known yet, and renaming means copying.
#[cfg(feature = "s3")]
fn remote_key(id: &str) -> String {
    format!("videos/{id}.upload")
}

/// Removes an upload's rows, once it's finished or given up on.
fn forget(host: &Host, id: &str) -> Result<()> {
    host.db.execute("DELETE FROM upload_parts WHERE upload = ?1", [id])?;
    host.db.execute("DELETE FROM uploads WHERE id = ?1", [id])?;
    Ok(())
}

fn file_for(host: &Host, id: &str) -> PathBuf {
    host.data_dir().join(STAGING_DIR).join(format!("{id}.{FILE_EXTENSION}"))
}

fn part_count(size: u64, part_size: u64) -> u64 {
    size.div_ceil(part_size)
}

/// Starts an upload of `size` bytes to `feed`.
pub fn create(host: &Host, feed: &str, meta: &VideoMetadata, size: u64) -> Result<UploadSession> {
    feed_store::require(host, feed)?;
    video::validate_metadata(meta)?;
    let limit = host.config.max_upload_bytes;
    if size > limit {
        return Err(Error::Invalid(format!("video is larger than this host's limit of {} MiB", limit / (1024 * 1024))));
    }
    if size == 0 {
        return Err(Error::Invalid("the video is empty".into()));
    }
    let id = nanoid!(12);
    let part_size = PART_BYTES.max(size.div_ceil(MAX_PARTS));
    let expires_at = unix_now() + LIFETIME_SECS;
    host.db.execute(
        "INSERT INTO uploads (id, feed, meta, size, part_size, part_key, expires_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, feed, serde_json::to_string(meta)?, size, part_size, nanoid!(32), expires_at],
    )?;
    match &host.blobs {
        Blobs::Local(_) => {
            let path = file_for(host, &id);
            dirs::ensure_dir(host.data_dir().join(STAGING_DIR))?;
            fs::File::create(&path)?.set_len(size)?;
        }
        #[cfg(feature = "s3")]
        Blobs::S3(store) => {
            let store_id = store.start_parts(&remote_key(&id), None)?;
            host.db.execute("UPDATE uploads SET store_id = ?2 WHERE id = ?1", [&id, &store_id])?;
        }
    }
    Ok(UploadSession {
        id,
        feed: feed.to_string(),
        size,
        part_size,
        part_count: part_count(size, part_size),
        expires_at,
        parts: Vec::new(),
    })
}

/// An upload that's still going.
pub fn require(host: &Host, id: &str) -> Result<UploadSession> {
    find(host, id)?.ok_or_else(|| Error::NotFound(format!("upload \"{id}\"")))
}

fn find(host: &Host, id: &str) -> Result<Option<UploadSession>> {
    let session = host
        .db
        .query_row(
            "SELECT feed, size, part_size, expires_at FROM uploads WHERE id = ?1 AND expires_at > ?2",
            params![id, unix_now()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?, row.get::<_, u64>(2)?, row.get::<_, u64>(3)?)),
        )
        .optional()?;
    let Some((feed, size, part_size, expires_at)) = session else { return Ok(None) };
    let parts = received_parts(host, id)?;
    Ok(Some(UploadSession { id: id.to_string(), feed, size, part_size, part_count: part_count(size, part_size), expires_at, parts }))
}

/// The parts that have arrived, in order, wherever they were sent.
fn received_parts(host: &Host, id: &str) -> Result<Vec<UploadedPart>> {
    #[cfg(feature = "s3")]
    if let Blobs::S3(store) = &host.blobs {
        let store_id: Option<String> = host.db.query_row("SELECT store_id FROM uploads WHERE id = ?1", [id], |row| row.get(0))?;
        let Some(store_id) = store_id else { return Ok(Vec::new()) };
        let mut parts: Vec<_> = store.parts(&remote_key(id), &store_id)?;
        parts.sort_by_key(|part| part.number);
        return Ok(parts.into_iter().map(|part| UploadedPart { number: part.number, etag: part.etag }).collect());
    }
    let mut query = host.db.prepare("SELECT number, etag FROM upload_parts WHERE upload = ?1 ORDER BY number")?;
    let parts = query
        .query_map([id], |row| Ok(UploadedPart { number: row.get(0)?, etag: row.get(1)? }))?
        .collect::<sql::Result<_>>()?;
    Ok(parts)
}

/// Where to send some of an upload's parts. Needs no login, and can be on another service.
pub fn part_urls(host: &Host, id: &str, numbers: &[u64]) -> Result<PartUrls> {
    let session = require(host, id)?;
    let in_range = |number: u64| {
        if number == 0 || number > session.part_count {
            return Err(Error::Invalid(format!("this upload has parts 1 to {}", session.part_count)));
        }
        Ok(number)
    };
    #[cfg(feature = "s3")]
    if let Blobs::S3(store) = &host.blobs {
        let store_id: Option<String> = host.db.query_row("SELECT store_id FROM uploads WHERE id = ?1", [id], |row| row.get(0))?;
        let store_id = store_id.ok_or_else(|| Error::Invalid("this upload isn't taking any more parts".into()))?;
        let parts = numbers
            .iter()
            .map(|&number| Ok(PartUrl { number: in_range(number)?, url: store.part_url(&remote_key(id), &store_id, number, PART_URL_LIFETIME) }))
            .collect::<Result<_>>()?;
        return Ok(PartUrls { parts, expires_at: unix_now() + PART_URL_LIFETIME.as_secs() });
    }
    let key = part_key(host, id)?;
    let parts = numbers
        .iter()
        .map(|&number| {
            // Relative, so it works however the client reached this host.
            Ok(PartUrl { number: in_range(number)?, url: format!("/api/v1/uploads/{id}/parts/{number}?key={key}") })
        })
        .collect::<Result<_>>()?;
    Ok(PartUrls { parts, expires_at: session.expires_at })
}

/// The key that lets someone send this upload's parts.
pub fn part_key(host: &Host, id: &str) -> Result<String> {
    Ok(host.db.query_row("SELECT part_key FROM uploads WHERE id = ?1", [id], |row| row.get(0))?)
}

/// Where to write part `number`, if `key` is the upload's and it has a part with that number.
pub fn part_target(host: &Host, id: &str, number: u64, key: &str) -> Result<PartTarget> {
    let session = require(host, id)?;
    if !same_secret(&part_key(host, id)?, key) {
        return Err(Error::Forbidden("that isn't this upload's key".into()));
    }
    if number == 0 || number > session.part_count {
        return Err(Error::Invalid(format!("this upload has parts 1 to {}", session.part_count)));
    }
    let offset = (number - 1) * session.part_size;
    Ok(PartTarget { path: file_for(host, id), offset, size: session.part_size.min(session.size - offset) })
}

/// Comparing every byte, so how long a comparison takes says nothing about a key.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// Notes that a part has arrived in full, replacing it if it was sent before.
pub fn record_part(host: &Host, id: &str, number: u64, etag: &str) -> Result<()> {
    host.db.execute(
        "INSERT INTO upload_parts (upload, number, etag) VALUES (?1, ?2, ?3)
         ON CONFLICT (upload, number) DO UPDATE SET etag = excluded.etag",
        params![id, number, etag],
    )?;
    Ok(())
}

/// Turns a finished upload into a video. `parts` is every part with the etag it was given, so a
/// client can't finish with anything other than what it thinks it sent.
///
/// Doing this twice returns the same video, as an answer can get lost on the way back.
pub fn complete(host: &Host, id: &str, parts: &[UploadedPart]) -> Result<video::VideoInfo> {
    let Some(session) = find(host, id)? else {
        return video::require(host, id).map_err(|_| Error::NotFound(format!("upload \"{id}\"")));
    };
    let mut sent = parts.to_vec();
    sent.sort_by_key(|part| part.number);
    // Quotes around etags aren't part of what they say, and only some services keep them.
    let same = |a: &UploadedPart, b: &UploadedPart| a.number == b.number && a.etag.trim_matches('"') == b.etag.trim_matches('"');
    let matches = sent.len() == session.parts.len() && sent.iter().zip(&session.parts).all(|(a, b)| same(a, b));
    if !matches || sent.len() as u64 != session.part_count {
        let missing = (1..=session.part_count).filter(|n| !session.parts.iter().any(|p| p.number == *n)).count();
        return Err(Error::Invalid(if missing > 0 {
            format!("{missing} of {} parts haven't arrived yet", session.part_count)
        } else {
            "the parts listed aren't the ones this host received".to_string()
        }));
    }
    let meta = host.db.query_row("SELECT meta FROM uploads WHERE id = ?1", [id], |row| row.get::<_, String>(0))?;
    let meta: VideoMetadata = serde_json::from_str(&meta)?;

    let info = match &host.blobs {
        Blobs::Local(_) => {
            let path = file_for(host, id);
            let mut head = [0; video::SNIFF_LEN];
            let read = fs::File::open(&path)?.read(&mut head)?;
            let key = video::upload_key(id, &head[..read])?;
            host.blobs.put_file(&key, &path, "application/octet-stream")?;
            let stored = video::store_finished_file(host, id, &session.feed, &key, &head[..read], meta, session.size);
            if stored.is_err() {
                let _ = fs::rename(host.data_dir().join(&key), &path);
            }
            stored?
        }
        #[cfg(feature = "s3")]
        Blobs::S3(store) => {
            let key = remote_key(id);
            let store_id: Option<String> = host.db.query_row("SELECT store_id FROM uploads WHERE id = ?1", [id], |row| row.get(0))?;
            let store_id = store_id.ok_or_else(|| Error::Invalid("this upload wasn't a video, so all that's left is to give up on it".into()))?;
            let sizes = store.parts(&key, &store_id)?;
            for part in &sizes {
                let expected = session.part_size.min(session.size - (part.number - 1) * session.part_size);
                if part.size != expected {
                    return Err(Error::Invalid(format!("part {} should be {expected} bytes", part.number)));
                }
            }
            let etags: Vec<String> = session.parts.iter().map(|part| part.etag.clone()).collect();
            store.finish_parts(&key, &store_id, &etags)?;
            host.db.execute("UPDATE uploads SET store_id = NULL WHERE id = ?1", [id])?;
            let head = store.head(&key, video::SNIFF_LEN)?;
            video::store_finished_file(host, id, &session.feed, &key, &head, meta, session.size)?
        }
    };
    forget(host, id)?;
    Ok(info)
}

/// Gives up on an upload, discarding what it received.
pub fn abort(host: &Host, id: &str) -> Result<()> {
    require(host, id)?;
    discard_files(host, id)?;
    forget(host, id)
}

/// Removes the rows of a feed's unfinished uploads, before the feed goes. Their files follow in the
/// next [`sweep`].
pub(super) fn forget_for_feed(host: &Host, feed: &str) -> Result<()> {
    let ids: Vec<String> = host.db.prepare("SELECT id FROM uploads WHERE feed = ?1")?.query_map([feed], |row| row.get(0))?.collect::<sql::Result<_>>()?;
    for id in &ids {
        let _ = discard_files(host, id);
        forget(host, id)?;
    }
    Ok(())
}


/// Removes uploads past their expiry, and any file no upload claims any more, as when its feed was
/// deleted. Returns how many files went.
pub fn sweep(host: &Host) -> Result<u64> {
    let expired: Vec<String> =
        host.db.prepare("SELECT id FROM uploads WHERE expires_at <= ?1")?.query_map([unix_now()], |row| row.get(0))?.collect::<sql::Result<_>>()?;
    let mut removed = 0;
    for id in expired {
        if discard_files(host, &id).is_ok() {
            removed += 1;
        }
        forget(host, &id)?;
    }
    let Ok(entries) = fs::read_dir(host.data_dir().join(STAGING_DIR)) else { return Ok(removed) };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension().is_none_or(|ext| ext != FILE_EXTENSION) {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else { continue };
        let claimed: bool = host.db.query_row("SELECT EXISTS (SELECT 1 FROM uploads WHERE id = ?1)", [id], |row| row.get(0))?;
        if !claimed && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::VideoMetadata;

    fn meta() -> VideoMetadata {
        serde_json::from_str(r#"{"title":"Clip","thumbnail":null,"description":null,"tags":[],"references":{},"related":[]}"#).unwrap()
    }

    fn with_feed() -> (Host, tempfile::TempDir) {
        let (host, dir) = Host::for_test();
        let fields = serde_json::from_str(r#"{"title":"Cats","link":"","description":""}"#).unwrap();
        feed_store::create(&host, "cats", &crate::account::tests::sample().public_key(), fields).unwrap();
        (host, dir)
    }

    fn mp4(size: usize) -> Vec<u8> {
        let mut bytes = b"\0\0\0\x18ftypisom\0\0\0\0".to_vec();
        bytes.resize(size, 7);
        bytes
    }

    fn send(host: &Host, session: &UploadSession, number: u64, bytes: &[u8], etag: &str) {
        use std::io::{Seek as _, SeekFrom, Write as _};
        let key = part_key(host, &session.id).unwrap();
        let target = part_target(host, &session.id, number, &key).unwrap();
        let mut file = fs::OpenOptions::new().write(true).open(&target.path).unwrap();
        file.seek(SeekFrom::Start(target.offset)).unwrap();
        file.write_all(bytes).unwrap();
        record_part(host, &session.id, number, etag).unwrap();
    }

    #[test]
    fn parts_cover_the_file_and_stay_within_the_limit() {
        let (host, _dir) = with_feed();
        let small = create(&host, "cats", &meta(), 1).unwrap();
        assert_eq!((small.part_size, small.part_count), (PART_BYTES, 1));
        let exact = create(&host, "cats", &meta(), PART_BYTES * 2).unwrap();
        assert_eq!(exact.part_count, 2);
        let over = create(&host, "cats", &meta(), PART_BYTES * 2 + 1).unwrap();
        assert_eq!(over.part_count, 3);
        let key = part_key(&host, &over.id).unwrap();
        assert_eq!(part_target(&host, &over.id, 3, &key).unwrap().size, 1);
        assert_eq!(part_target(&host, &over.id, 3, &key).unwrap().offset, PART_BYTES * 2);
        assert!(part_target(&host, &over.id, 0, &key).is_err());
        assert!(part_target(&host, &over.id, 4, &key).is_err());
        assert!(matches!(part_target(&host, &over.id, 1, "wrong"), Err(Error::Forbidden(_))));
        // Even the largest upload a host could allow fits in the number of parts.
        assert!(part_count(u64::MAX / 2, PART_BYTES.max((u64::MAX / 2).div_ceil(MAX_PARTS))) <= MAX_PARTS);
    }

    #[test]
    fn sizes_are_limited() {
        let (host, _dir) = with_feed();
        assert!(create(&host, "cats", &meta(), 0).is_err());
        assert!(create(&host, "cats", &meta(), host.config.max_upload_bytes + 1).is_err());
        assert!(matches!(create(&host, "nope", &meta(), 1), Err(Error::NotFound(_))));
    }

    #[test]
    fn finishes_only_with_every_part_as_it_arrived() {
        let (host, _dir) = with_feed();
        let bytes = mp4(1000);
        let session = create(&host, "cats", &meta(), bytes.len() as u64).unwrap();
        let part = |etag: &str| vec![UploadedPart { number: 1, etag: etag.into() }];

        assert!(complete(&host, &session.id, &part("a")).unwrap_err().to_string().contains("haven't arrived"));
        send(&host, &session, 1, &bytes, "a");
        assert!(complete(&host, &session.id, &part("b")).unwrap_err().to_string().contains("aren't the ones"));
        assert!(complete(&host, &session.id, &[]).is_err());

        let info = complete(&host, &session.id, &part("a")).unwrap();
        assert_eq!((info.id.as_str(), info.size), (session.id.as_str(), 1000));
        assert_eq!(video::video_file(&host, &info.id).unwrap().map(|f| fs::read(host.blobs.local_path(&f.key).unwrap()).unwrap()), Some(bytes));
        // Asking again, if the answer got lost.
        assert_eq!(complete(&host, &session.id, &part("a")).unwrap().id, info.id);
        assert!(!file_for(&host, &session.id).exists());
    }

    #[test]
    fn things_that_arent_videos_are_refused_and_can_be_replaced() {
        let (host, _dir) = with_feed();
        let session = create(&host, "cats", &meta(), 500).unwrap();
        send(&host, &session, 1, &[b'x'; 500], "a");
        let parts = [UploadedPart { number: 1, etag: "a".into() }];
        assert!(complete(&host, &session.id, &parts).is_err());
        assert!(video::get(&host, &session.id).unwrap().is_none());
        // Still there, so sending the right bytes fixes it.
        let bytes = mp4(500);
        send(&host, &session, 1, &bytes, "b");
        let parts = [UploadedPart { number: 1, etag: "b".into() }];
        complete(&host, &session.id, &parts).unwrap();
    }

    #[test]
    fn progress_can_be_read_back() {
        let (host, _dir) = with_feed();
        let session = create(&host, "cats", &meta(), PART_BYTES * 3).unwrap();
        send(&host, &session, 2, b"", "two");
        send(&host, &session, 1, b"", "one");
        send(&host, &session, 1, b"", "one again");
        let parts = require(&host, &session.id).unwrap().parts;
        assert_eq!(parts, [UploadedPart { number: 1, etag: "one again".into() }, UploadedPart { number: 2, etag: "two".into() }]);
    }

    #[test]
    fn unfinished_uploads_get_cleaned_up() {
        let (host, _dir) = with_feed();
        let aborted = create(&host, "cats", &meta(), 10).unwrap();
        abort(&host, &aborted.id).unwrap();
        assert!(!file_for(&host, &aborted.id).exists());
        assert!(matches!(require(&host, &aborted.id), Err(Error::NotFound(_))));
        assert!(matches!(abort(&host, &aborted.id), Err(Error::NotFound(_))));

        let (expired, active, orphaned) =
            (create(&host, "cats", &meta(), 10).unwrap(), create(&host, "cats", &meta(), 10).unwrap(), create(&host, "cats", &meta(), 10).unwrap());
        host.db.execute("UPDATE uploads SET expires_at = 1 WHERE id = ?1", [&expired.id]).unwrap();
        assert!(matches!(require(&host, &expired.id), Err(Error::NotFound(_))));
        host.db.execute("DELETE FROM uploads WHERE id = ?1", [&orphaned.id]).unwrap();
        // Other things waiting there, such as conversion output, aren't this code's.
        let other = host.data_dir().join(STAGING_DIR).join("x.master.mp4");
        fs::write(&other, b"converting").unwrap();

        assert_eq!(sweep(&host).unwrap(), 2);
        assert!(!file_for(&host, &expired.id).exists() && !file_for(&host, &orphaned.id).exists());
        assert!(file_for(&host, &active.id).exists() && other.exists());
    }

    #[test]
    fn deleting_a_feed_ends_its_uploads() {
        let (host, _dir) = with_feed();
        let session = create(&host, "cats", &meta(), 10).unwrap();
        feed_store::remove(&host, "cats").unwrap();
        assert!(matches!(require(&host, &session.id), Err(Error::NotFound(_))));
        assert!(!file_for(&host, &session.id).exists());
    }
}
