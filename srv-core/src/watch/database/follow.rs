use rusqlite::{Connection, OptionalExtension};
use thiserror::Error;
use const_format::concatcp;
use crate::feed::Feed;

use super::super::{
    database::DatabaseError,
    feed::FollowedFeed,
};

const TABLE_NAME: &str = "following";

#[derive(Debug, Error)]
pub enum DatabaseSubscriptionError {
    #[error("Query Error")]
    QueryError,
    #[error("{0}")]
    DatabaseError(#[from]DatabaseError),
}
type Result<T> = std::result::Result<T, DatabaseSubscriptionError>;

fn subscription_table_exists(db: &Connection) -> Result<bool> {
    Ok(db.table_exists(None, TABLE_NAME).map_err(DatabaseError::from)?)
}

fn ensure_subscription_table(db: &Connection) -> Result<()> {
    if !subscription_table_exists(db)? {
        db.execute(concatcp![
            "CREATE TABLE IF NOT EXISTS ",TABLE_NAME,
            "(",
            "url TEXT PRIMARY KEY, ",
            "name TEXT, ",
            "description TEXT, ",
            "pfp TEXT, ",
            "link TEXT",
            ");"
        ],[]).map_err(DatabaseError::from)?;
    }

    Ok(())
}





pub async fn follow(db: &Connection, url: String, feed: Feed) -> Result<FollowedFeed> {
    ensure_subscription_table(db)?;

    db.execute(concatcp![
        "INSERT INTO ",TABLE_NAME,"(url, name, description, pfp, link)",
        "VALUES (?1,?2,?3,?4,?5);"
    ], [&url, feed.title(), feed.description(), "", feed.link()]) // TODO: Save profile pic
        .map_err(DatabaseError::from)?;

    Ok(FollowedFeed::new_fresh(url, feed))
}


pub fn get_followed_feed(db: &Connection, url: &str) -> Result<Option<FollowedFeed>> {
    ensure_subscription_table(db)?;

    Ok(db.prepare(concatcp![
            "SELECT url, name, description, pfp, link ",
            "FROM ",TABLE_NAME,
            "WHERE url = ?1"
    ])
        .map_err(DatabaseError::from)?
        .query_row([url], |sub| Ok(FollowedFeed {
            url: sub.get(0)?,
            feed: super::super::feed::FeedState::Stale {
                name: sub.get(1)?,
                description: sub.get(2)?,
                pfp: sub.get(3).ok(),
                link: sub.get(4)?,
            }
        }))
        .optional()
        .map_err(DatabaseError::from)?) // Handle query error
}

pub fn get_all_followed_feeds(db: &Connection) -> Result<Vec<FollowedFeed>> {
    ensure_subscription_table(db)?;

    db.prepare(concatcp!["SELECT url, name, description, pfp, link FROM ",TABLE_NAME])
        .map_err(DatabaseError::from)?
        .query_map([], |sub| Ok(FollowedFeed {
            url: sub.get(0)?,
            feed: super::super::feed::FeedState::Stale {
                name: sub.get(1)?,
                description: sub.get(2)?,
                pfp: sub.get(3).ok(),
                link: sub.get(4)?,
            }
        }))
        .map_err(DatabaseError::from)? // Handle query error
        .collect::<std::result::Result<Vec<_>,_>>() // Vec<Result> to Result<Vec>
        .map_err(|e| DatabaseError::from(e).into()) // Convert to expected err
}

pub fn delete_from_following(db: &Connection, url: &str) -> Result<()> {
    if !subscription_table_exists(db)? {
        return Err(DatabaseSubscriptionError::QueryError);
    }
    db.execute(concatcp![
        "DELETE from ",TABLE_NAME," WHERE url=?1;"
    ], [url])
        .map_err(DatabaseError::from)?;

    Ok(())
}

