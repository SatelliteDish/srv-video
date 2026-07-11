use rss::{Channel, extension::Extension};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use rsa::{
    RsaPublicKey,
};

use std::{
    fs,
    io,
    path::Path,
    collections::BTreeMap,
};

mod metadata;
pub use metadata::VideoMetadata;

mod source;
pub use source::VideoSource;

mod post;
pub use post::VideoPost;

mod public_key;
use public_key::public_key_to_extension;

use crate::feed::public_key::extension_to_public_key;

pub const EXTENSION_PREFIX: &str = "srv";


#[derive(Debug,Error)]
pub enum FeedError {
    #[error("Missing required field \"{0}\"")]
    MissingRequiredField(String),
    #[error("\"{field}\" had an unexpected value of \"{value}\"")]
    InvalidField {
        field: String,
        value: String,
    },
    #[error("Feed could not be parsed at all, are you sure this is a feed?")]
    InvalidFeed,
    #[error("Could not find feed at \"{0}\"")]
    NotFound(String),
    #[error("{0}")]
    Io(#[from]io::Error),
    #[error("{0}")]
    Rss(#[from]rss::Error),
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feed {
    pub title: String,
    pub owner: RsaPublicKey,
    pub link: String,
    pub description: String,
    pub videos: Vec<VideoPost>,
    pub image: Option<String>,
}

impl Feed {
    pub fn new(title: String, owner: RsaPublicKey) -> Self {
        Self {
            title,
            owner,
            link: String::default(),
            description: String::default(),
            videos: Vec::default(),
            image: None,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn with_title(&mut self, title: String) -> &mut Self {
        self.title = title;
        self
    }

    pub fn link(&self) -> &str {
        &self.link
    }

    pub fn with_link(&mut self, link: String) -> &mut Self {
        self.link = link;
        self
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn with_desctiption(&mut self, description: String) -> &mut Self {
        self.description = description;
        self
    }

    pub fn from_path(path: &Path) -> Result<Feed,FeedError> {
        // Check path exists
        if !fs::exists(&path).map_err(FeedError::Io)? {
           return Err(
                FeedError::NotFound(path.to_string_lossy().into_owned())
            );
        }


        // Read file
        let file = fs::File::open(&path)
            .map_err(FeedError::Io)?;

        // Parse to Feed
        let stream = io::BufReader::new(&file);
        Channel::read_from(stream)
            .map(|fd| fd.try_into().unwrap())
            .map_err(|_| FeedError::InvalidFeed)
    }

    pub fn write_to_path(self, path: &Path) -> Result<(), FeedError> {
        let file = fs::File::create(&path)
            .map_err(FeedError::Io)?;
        Into::<Channel>::into(self).write_to(&file)
            .map(|_| ())
            .map_err(FeedError::Rss)
    }
}

impl TryFrom<Channel> for Feed {
    type Error = FeedError;

   fn try_from(ch: Channel) -> Result<Self, Self::Error> {
        Ok(Self {
            title: ch.title.clone(),
            owner: ch.extensions().get("srv")
                .ok_or(FeedError::MissingRequiredField(format!("srv")))?
                .get("srv:owner")
                .ok_or(FeedError::MissingRequiredField(format!("srv:owner")))?
                .get(0)
                .ok_or(FeedError::MissingRequiredField(format!("srv:owner")))?
                .children
                .get("srv:RSAKeyValue")
                .ok_or(FeedError::MissingRequiredField(format!("srv:RSAKeyValue")))?
                .get(0)
                .ok_or(FeedError::MissingRequiredField(format!("srv:RSAKeyValue")))
                .map(|ext| extension_to_public_key(ext.clone()))??,
            link: ch.link.clone(),
            description: ch.description.clone(),
            image: None,
            videos: ch.items()
                .into_iter()
                .map(|it| VideoPost::try_from(it.clone()).unwrap())
                .collect(),
        })
    }
}

impl From<Feed> for Channel {
    fn from(feed: Feed) -> Self {
        Channel {
            title: feed.title.to_string(),
            link: feed.link.to_string(),
            description: feed.description.to_string(),
            namespaces: BTreeMap::from([
                (
                    "srv".to_string(),
                    "https://srv-video.org/ns/1.0".to_string(),
                )
            ]),
            items: feed.videos.into_iter().map(|v| v.into()).collect(),
            extensions: BTreeMap::from([
                (String::from("srv"), BTreeMap::from([
                    (format!("{EXTENSION_PREFIX}:owner"), vec![
                        Extension {
                            name: format!("{EXTENSION_PREFIX}:owner"),
                            value: None,
                            attrs: BTreeMap::new(),
                            children: public_key_to_extension(feed.owner),
                        }
                    ]),
                ])),
            ]),
            // TODO: add image support
            ..Default::default()
        }
    }
}
