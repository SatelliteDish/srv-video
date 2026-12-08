use std::{
    fs,
    time::{self, UNIX_EPOCH},
    str::FromStr as _,
    path::Path,
};
use crate::feed::{
    Feed,
    VideoPost,
    VideoSource,
};
use mime::Mime;
use std::collections::HashMap;

use super::super::{config::get_config, database::{get_db_connection, videos::register_video}, ensure_dir};

use super::{
    get_data_dir,
    IoErr,
};
use super::{FeedErr,FEED_FILE};



#[derive(Debug)]
pub struct AddVideoRequest {
    pub path: String,
    pub title: String,
    pub description: Option<String>,
    pub thumbnail: Option<String>,
    pub tags: Vec<String>,
    pub references: HashMap<String, Vec<String>>,
    pub related: Vec<String>,
    pub comments: bool,
    pub ratings: bool,
}

#[derive(Debug,Default)]
pub struct AddVideoRequestBuilder {
    pub path: String,
    pub title: String,
    pub description: Option<String>,
    pub thumbnail: Option<String>,
    pub tags: Option<Vec<String>>,
    pub references: Option<HashMap<String, Vec<String>>>,
    pub related: Option<Vec<String>>,
    pub comments: Option<bool>,
    pub ratings: Option<bool>,
}

impl AddVideoRequestBuilder {
    pub fn new(path: &Path, title: String) -> Self {
        Self {
            path: path.to_string_lossy().to_string(),
            title,
            ..Self::default()
        }
    }

    pub fn description(&mut self, description: String) -> &mut Self {
        self.description = Some(description);
        self
    }

    pub fn description_opt(&mut self, description_opt: Option<String>) -> &mut Self {
        self.description = description_opt;
        self
    }

    pub fn thumbnail(&mut self, thumbnail: String) -> &mut Self {
        self.thumbnail = Some(thumbnail);
        self
    }

    pub fn thumbnail_opt(&mut self, thumbnail_opt: Option<String>) -> &mut Self {
        self.thumbnail = thumbnail_opt;
        self
    }

    pub fn tags(&mut self, tags: Vec<String>) -> &mut Self {
        self.tags = Some(tags);
        self
    }

    pub fn tags_opt(&mut self, tags_opt: Option<Vec<String>>) -> &mut Self {
        self.tags = tags_opt;
        self
    }

    pub fn references(&mut self, references: HashMap<String,Vec<String>>) -> &mut Self {
        self.references = Some(references);
        self
    }

    pub fn references_opt(&mut self, references_opt: Option<HashMap<String,Vec<String>>>) -> &mut Self {
        self.references = references_opt;
        self
    }

    pub fn related(&mut self, related: Vec<String>) -> &mut Self {
        self.related = Some(related);
        self
    }

    pub fn related_opt(&mut self, related_opt: Option<Vec<String>>) -> &mut Self {
        self.related = related_opt;
        self
    }

    pub fn comments(&mut self, comments: bool) -> &mut Self {
        self.comments = Some(comments);
        self
    }

    pub fn comments_opt(&mut self, comments_opt: Option<bool>) -> &mut Self {
        self.comments = comments_opt;
        self
    }

    pub fn ratings(&mut self, ratings: bool) -> &mut Self {
        self.ratings = Some(ratings);
        self
    }

    pub fn ratings_opt(&mut self, ratings_opt: Option<bool>) -> &mut Self {
        self.ratings = ratings_opt;
        self
    }

    pub fn build(self) -> AddVideoRequest {
        AddVideoRequest {
            path: self.path,
            title: self.title,
            description: self.description,
            thumbnail: self.thumbnail,
            tags: self.tags.unwrap_or_default(),
            references: self.references.unwrap_or_default(),
            related: self.related.unwrap_or_default(),
            comments: self.comments.unwrap_or(false),
            ratings: self.ratings.unwrap_or(false),
        }
    }
}

pub async fn post_to_feed(req: AddVideoRequest) -> Result<(), FeedErr> {
    let data_dir = get_data_dir()?;
    let config = get_config(None);


    // Build feed file path
    let mut feed_path = data_dir.clone();
    feed_path.push(FEED_FILE);

    let mut feed = Feed::from_path(&feed_path).unwrap();


    // Build path for video storage
    let mut video_path = data_dir;
    video_path.push("videos");

    ensure_dir(&video_path)?;
    video_path.push(format!("{}.mp4", time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs().to_string()));


    // Save file to database
    let video_file = fs::read(req.path).map_err(IoErr::from)?;
    let video_bytes = video_file.as_slice();

    fs::write(
        &video_path,
        video_bytes,
    ).map_err(IoErr::from)?;

    let db = get_db_connection().unwrap();
    let id = register_video(&db, &video_path.to_string_lossy()).await.unwrap();


    // Build VideoPost from req
    let post = VideoPost {
        meta: crate::feed::VideoMetadata {
            title: req.title,
            thumbnail: req.thumbnail,
            description: req.description,
            tags: req.tags,
            references: req.references,
            related: req.related,
        },
        comment_url: None,
        rating_url: None,
        src_set: vec![VideoSource {
            url: format!("{}/stream/{id}", &config.address()),
            mime: Mime::from_str("video/mp4").unwrap().to_string(),
            dimensions: None,
        }],
    };


    // Add video to the feed
    feed.videos.push(post.into());
    feed.write_to_path(&feed_path).unwrap();
    Ok(())
}

fn save_and_optimize_video() {

}

