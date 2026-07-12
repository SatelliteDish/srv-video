use blake3::hash;
use serde::{Serialize,Deserialize};
use std::{
    fs, io::{Read, Write}, path::PathBuf,
};
use srv_core::feed::{
    Feed,
    VideoPost,
};

use crate::{
    get_cache_dir,
    ensure_dir,
};

#[derive(Debug,Serialize,Deserialize)]
pub struct CachedFeed {
    fetched: u64,
    videos: Vec<VideoPost>,
}


fn ensure_feed_dir(url: &str) -> Option<PathBuf> {
    let mut dir = get_cache_dir()?;
    let hashed = hash(url.as_bytes()).to_string();
    dir.push(&hashed);

    ensure_dir(&dir);

    Some(dir)
}

pub fn cache_feed(url: &str, feed: &Feed) {
    let mut path = ensure_feed_dir(url).unwrap();
    path.push("feed.json");
    let mut file = fs::File::create(&path).unwrap();
    file.write(serde_json::to_string(&feed.videos).unwrap().as_bytes()).unwrap();
}

pub fn get_cached_videos(url: &str) -> Vec<VideoPost> {
    let mut path = ensure_feed_dir(url).unwrap();
    path.push("feed.json");
    if let Ok(mut file) = fs::File::open(url) {
        let mut file_str = String::new();
        file.read_to_string(&mut file_str).unwrap();

        serde_json::from_str::<Vec<VideoPost>>(&file_str).unwrap_or(vec![])
    } else {
        vec![]
    }
}
