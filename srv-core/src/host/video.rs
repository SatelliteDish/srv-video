//! Videos this host serves: where each file lives, and publishing new ones to the feed.
use nanoid::nanoid;
use rusqlite::{Connection, OptionalExtension as _, params};
use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{HostConfig, feed_store, open_db};
use crate::{
    Result, dirs,
    feed::{VideoMetadata, VideoPost, VideoSource},
    protocol,
};

pub(super) const SCHEMA_V1: &str = "
    CREATE TABLE videos (
        id   TEXT PRIMARY KEY,
        path TEXT NOT NULL
    );
";

const VIDEO_DIR: &str = "videos";

/// A stored video file. `id` is what appears in the stream URL.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub id: String,
    pub path: PathBuf,
}

fn insert(db: &Connection, video: &Video) -> Result<()> {
    db.execute(
        "INSERT INTO videos (id, path) VALUES (?1, ?2)",
        params![video.id, video.path.to_string_lossy()],
    )?;
    Ok(())
}

pub fn get(db: &Connection, id: &str) -> Result<Option<Video>> {
    Ok(db
        .query_row("SELECT id, path FROM videos WHERE id = ?1", [id], |row| {
            Ok(Video { id: row.get(0)?, path: PathBuf::from(row.get::<_, String>(1)?) })
        })
        .optional()?)
}

pub fn list(db: &Connection) -> Result<Vec<Video>> {
    db.prepare("SELECT id, path FROM videos")?
        .query_map([], |row| {
            Ok(Video { id: row.get(0)?, path: PathBuf::from(row.get::<_, String>(1)?) })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
}

/// Copies `file` into the data dir, registers it, and publishes it to the feed.
// TODO: transcode into the configured resolutions/formats instead of copying as-is.
pub fn add_video(config: &HostConfig, file: &Path, meta: VideoMetadata) -> Result<VideoPost> {
    // Load first so a missing feed fails before anything is copied.
    let mut feed = feed_store::load(config)?;

    let id = nanoid!(10);
    let dest = dirs::ensure_dir(config.data_dir()?.join(VIDEO_DIR))?.join(format!("{id}.mp4"));
    fs::copy(file, &dest)?;
    insert(&open_db(config)?, &Video { id: id.clone(), path: dest })?;

    let post = VideoPost {
        meta,
        comment_url: None,
        rating_url: None,
        src_set: vec![VideoSource {
            url: protocol::stream_url(&config.public_url, &id),
            mime: protocol::VIDEO_MP4.into(),
            dimensions: None,
        }],
    };
    feed.videos.push(post.clone());
    feed_store::save(config, feed)?;
    Ok(post)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_then_get_and_list() {
        let db = super::super::test_db();
        let video = Video { id: "abc".into(), path: "/videos/abc.mp4".into() };
        insert(&db, &video).unwrap();

        assert_eq!(get(&db, "abc").unwrap(), Some(video.clone()));
        assert_eq!(get(&db, "missing").unwrap(), None);
        assert_eq!(list(&db).unwrap(), vec![video]);
    }

    #[test]
    fn ids_are_unique() {
        let db = super::super::test_db();
        let video = Video { id: "abc".into(), path: "/a".into() };
        insert(&db, &video).unwrap();
        assert!(insert(&db, &video).is_err());
    }
}
