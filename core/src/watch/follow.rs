//! Feeds the viewer follows. The DB keeps a summary of each, so the list can be shown without
//! fetching every feed; [`FollowedFeed::refresh`] fetches the full feed on demand.
//!
//! Following is entirely local: hosts aren't told who follows them.
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};

use super::fetch_feed;
use crate::{Result, feed::Feed, unix_now};

pub(super) const SCHEMA_V1: &str = "
    CREATE TABLE follows (
        url         TEXT PRIMARY KEY,
        title       TEXT NOT NULL,
        description TEXT NOT NULL,
        link        TEXT NOT NULL,
        image       TEXT
    );
";

/// Added follow tokens for host follower counts, since removed (see V3).
pub(super) const SCHEMA_V2: &str = "
    ALTER TABLE follows ADD COLUMN token TEXT;
";

/// Follows are local only again.
pub(super) const SCHEMA_V3: &str = "
    ALTER TABLE follows DROP COLUMN token;
";

/// What the DB remembers about a followed feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedSummary {
    pub title: String,
    pub description: String,
    pub link: String,
    pub image: Option<String>,
}

impl From<&Feed> for FeedSummary {
    fn from(feed: &Feed) -> Self {
        Self {
            title: feed.title.clone(),
            description: feed.description.clone(),
            link: feed.link.clone(),
            image: feed.image.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum FeedState {
    /// Only the stored summary is known.
    Stale(FeedSummary),
    /// Fetched this session.
    Fresh { feed: Feed, fetched_at: u64 },
}

impl FeedState {
    pub fn fresh(feed: Feed) -> Self {
        Self::Fresh { feed, fetched_at: unix_now() }
    }

    pub fn is_fresh(&self) -> bool {
        matches!(self, Self::Fresh { .. })
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Fresh { feed, .. } => &feed.title,
            Self::Stale(summary) => &summary.title,
        }
    }

    pub fn description(&self) -> &str {
        match self {
            Self::Fresh { feed, .. } => &feed.description,
            Self::Stale(summary) => &summary.description,
        }
    }

    pub fn link(&self) -> &str {
        match self {
            Self::Fresh { feed, .. } => &feed.link,
            Self::Stale(summary) => &summary.link,
        }
    }
}

/// A feed the viewer follows. Its state may be stale or fresh.
#[derive(Debug, Clone)]
pub struct FollowedFeed {
    pub url: String,
    pub state: FeedState,
}

impl FollowedFeed {
    /// Fetches the feed if it's stale, and returns it.
    pub async fn refresh(&mut self) -> Result<&Feed> {
        if let FeedState::Stale(_) = self.state {
            self.state = FeedState::fresh(fetch_feed(&self.url).await?);
        }
        match &self.state {
            FeedState::Fresh { feed, .. } => Ok(feed),
            FeedState::Stale(_) => unreachable!("just refreshed"),
        }
    }
}

/// Follows `url`, or updates the stored summary if it's already followed.
pub fn follow(db: &Connection, url: String, feed: Feed) -> Result<FollowedFeed> {
    let FeedSummary { title, description, link, image } = FeedSummary::from(&feed);
    db.execute(
        "INSERT INTO follows (url, title, description, link, image) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(url) DO UPDATE SET
             title = excluded.title, description = excluded.description,
             link = excluded.link, image = excluded.image",
        params![url, title, description, link, image],
    )?;
    Ok(FollowedFeed { url, state: FeedState::fresh(feed) })
}

/// Follows `url` with only its summary, such as one from another device. Leaves it alone if it's already
/// followed. Returns whether it's new.
pub fn follow_summary(db: &Connection, url: &str, FeedSummary { title, description, link, image }: &FeedSummary) -> Result<bool> {
    let added = db.execute(
        "INSERT INTO follows (url, title, description, link, image) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (url) DO NOTHING",
        params![url, title, description, link, image],
    )?;
    Ok(added > 0)
}

/// Returns whether `url` was followed.
pub fn unfollow(db: &Connection, url: &str) -> Result<bool> {
    Ok(db.execute("DELETE FROM follows WHERE url = ?1", [url])? > 0)
}

pub fn get(db: &Connection, url: &str) -> Result<Option<FollowedFeed>> {
    Ok(db
        .query_row(
            "SELECT url, title, description, link, image FROM follows WHERE url = ?1",
            [url],
            from_row,
        )
        .optional()?)
}

pub fn is_followed(db: &Connection, url: &str) -> Result<bool> {
    Ok(get(db, url)?.is_some())
}

pub fn list(db: &Connection) -> Result<Vec<FollowedFeed>> {
    db.prepare("SELECT url, title, description, link, image FROM follows ORDER BY title")?
        .query_map([], from_row)?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
}

fn from_row(row: &Row) -> rusqlite::Result<FollowedFeed> {
    Ok(FollowedFeed {
        url: row.get(0)?,
        state: FeedState::Stale(FeedSummary {
            title: row.get(1)?,
            description: row.get(2)?,
            link: row.get(3)?,
            image: row.get(4)?,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(title: &str) -> Feed {
        Feed { description: format!("{title} description"), ..Feed::new(title.into()) }
    }

    #[test]
    fn follow_list_unfollow() {
        let db = super::super::test_db();
        follow(&db, "https://b.example/feed.xml".into(), feed("B")).unwrap();
        follow(&db, "https://a.example/feed.xml".into(), feed("A")).unwrap();

        let titles: Vec<_> = list(&db).unwrap().iter().map(|f| f.state.title().to_string()).collect();
        assert_eq!(titles, ["A", "B"]);
        assert!(list(&db).unwrap().iter().all(|f| !f.state.is_fresh()));

        assert!(unfollow(&db, "https://a.example/feed.xml").unwrap());
        assert!(!unfollow(&db, "https://a.example/feed.xml").unwrap());
        assert!(!is_followed(&db, "https://a.example/feed.xml").unwrap());
        assert!(is_followed(&db, "https://b.example/feed.xml").unwrap());
    }

    #[test]
    fn following_again_updates_the_summary() {
        let db = super::super::test_db();
        let url = "https://a.example/feed.xml";
        follow(&db, url.into(), feed("Old")).unwrap();
        follow(&db, url.into(), feed("New")).unwrap();

        let stored = get(&db, url).unwrap().unwrap();
        assert_eq!(stored.state.title(), "New");
        assert_eq!(list(&db).unwrap().len(), 1);
    }

    #[test]
    fn missing_image_stays_none() {
        let db = super::super::test_db();
        follow(&db, "u".into(), feed("A")).unwrap();
        let FeedState::Stale(summary) = get(&db, "u").unwrap().unwrap().state else { panic!() };
        assert_eq!(summary.image, None);
    }
}
