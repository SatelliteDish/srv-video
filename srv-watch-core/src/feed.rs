use srv_core::feed::{Feed, VideoPost};
use thiserror::Error;
use rss::Channel;
use std::time::{
    UNIX_EPOCH,
    SystemTime,
};

use crate::{
    cache::cache_feed, database::{
        follow::{
            self, delete_from_following, get_followed_feed,
        }, get_db_connection
    },
};

#[derive(Debug,Clone)]
pub enum FeedState {
    Stale {
        name: String,
        description: String,
        link: String,
        pfp: Option<String>,
    },
    Fresh(Feed, u64), // Saves instant fetched
}

impl FeedState {
    fn get_now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    pub fn new_fresh(feed: Feed) -> FeedState {
        FeedState::Fresh(feed, FeedState::get_now())
    }

    pub fn is_stale(&self) -> bool {
        match self {
            FeedState::Fresh(_,_) => false,
            FeedState::Stale{..} => true,
        }
    }

    pub fn is_fresh(&self) -> bool {
        match self {
            FeedState::Fresh(_,_) => true,
            FeedState::Stale{..} => false,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            FeedState::Fresh(feed, _) => feed.title(),
            FeedState::Stale { name, .. } => name,
        }
    }

    pub fn description(&self) -> &str {
        match self {
            FeedState::Fresh(feed, _) => feed.description(),
            FeedState::Stale { description, .. } => description,
        }
    }
}


/// Represents a feed that has been followed, which means it can be stale or fresh
#[derive(Debug, Clone)]
pub struct FollowedFeed {
    pub url: String,
    pub feed: FeedState,
}

impl FollowedFeed {
    pub fn new(url: String, feed: FeedState) -> Self {
        Self {
            url,
            feed,
        }
    }

    pub fn new_fresh(url: String, feed: Feed) -> Self {
        FollowedFeed::new(
            url,
            FeedState::new_fresh(feed),
        )
    }

    pub fn feed_url(&self) -> &str {
        &self.url
    }

    pub fn name(&self) -> &str {
        match &self.feed {
            FeedState::Fresh(feed, _) => feed.title(),
            FeedState::Stale { name, .. } => name,
        }
    }

    pub fn link(&self) -> &str {
        match &self.feed {
            FeedState::Fresh(feed, _) => feed.link(),
            FeedState::Stale { link, .. } => link,
        }
    }

    pub fn description(&self) -> &str {
        match &self.feed {
            FeedState::Fresh(feed, _) => feed.description(),
            FeedState::Stale { description, .. } => description,
        }
    }


    pub async fn refresh(&mut self) -> Result<(),FeedError> {
        if let FeedState::Stale {..} = self.feed {
            let feed = get_feed(&self.url).await?;
            self.feed = FeedState::new_fresh(feed);
        }
        Ok(())
    }

    pub async fn get_fresh_feed(&mut self) -> Result<&Feed,FeedError> {
        self.refresh().await?;

        match &self.feed {
            FeedState::Fresh(feed, _) => Ok(&feed),
            FeedState::Stale {..} => unreachable!(),
        }
    }

    pub async fn get_fresh_videos(&mut self) -> Result<&Vec<VideoPost>,FeedError> {
        self.get_fresh_feed().await
            .map(|feed| &feed.videos)
    }
}


#[derive(Debug, Error)]
pub enum FeedError {
    #[error("{0}")]
    NetworkErr(#[from]reqwest::Error),
    #[error("{0}")]
    RssErr(#[from]rss::Error),
}

pub async fn get_feed(url: &str) -> Result <Feed, FeedError> {
    let feed = reqwest::get(url).await?
        .bytes().await?;

    let channel = Channel::read_from(&feed[..])?;
    let feed = Feed::try_from(channel).unwrap();
    cache_feed(url, &feed);

    Ok(feed)
}

pub async fn follow_feed(url: String, feed: Feed) -> FollowedFeed {
    let db = get_db_connection();

    follow::follow(&db, url, feed).await.unwrap()
}

pub fn get_following() -> Vec<FollowedFeed> {
    let db = get_db_connection();
    follow::get_all_followed_feeds(&db)
        .unwrap()
}

pub fn unfollow(url: &str) {
    let db = get_db_connection();
    delete_from_following(&db, url).unwrap();

}

pub async fn feed_is_followed(url: &str) -> bool {
    let db = get_db_connection();

    let res = get_followed_feed(&db, url);

    match res {
        Ok(opt) => opt.is_some(),
        Err(_) => false,
    }
}
