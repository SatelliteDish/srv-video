//! Feeds: listing yours, creating (admins), editing and deleting (owners and admins).
use serde::{Deserialize, Serialize};

pub use crate::host::feed_store::{FeedFields, FeedInfo};

/// `GET`: feeds you own (admins: all feeds). `POST` [`CreateFeed`]: admins only.
pub const FEEDS: &str = "/api/v1/feeds";
/// `GET`, `PUT` [`FeedFields`], `DELETE`.
pub const FEED: &str = "/api/v1/feeds/{slug}";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateFeed {
    pub slug: String,
    /// SPKI PEM of the owner; must be the logged-in account's key.
    pub owner_key: String,
    #[serde(flatten)]
    pub fields: FeedFields,
}

#[cfg(feature = "client")]
impl super::ApiClient {
    pub async fn list_feeds(&self) -> crate::Result<Vec<FeedInfo>> {
        self.authed(|http| http.get(self.url(FEEDS))).await
    }

    /// Creates a feed owned by this client's account.
    pub async fn create_feed(&self, slug: &str, fields: FeedFields) -> crate::Result<FeedInfo> {
        let body = CreateFeed {
            slug: slug.to_string(),
            owner_key: crate::account::public_key_to_pem(&self.account().public_key()),
            fields,
        };
        self.authed(|http| http.post(self.url(FEEDS)).json(&body)).await
    }

    pub async fn get_feed(&self, slug: &str) -> crate::Result<FeedInfo> {
        let url = self.url(&super::path(FEED, "{slug}", slug));
        self.authed(|http| http.get(&url)).await
    }

    pub async fn update_feed(&self, slug: &str, fields: FeedFields) -> crate::Result<FeedInfo> {
        let url = self.url(&super::path(FEED, "{slug}", slug));
        self.authed(|http| http.put(&url).json(&fields)).await
    }

    pub async fn delete_feed(&self, slug: &str) -> crate::Result<()> {
        let url = self.url(&super::path(FEED, "{slug}", slug));
        self.authed(|http| http.delete(&url)).await
    }

    /// Where viewers follow the feed.
    pub fn public_feed_url(&self, slug: &str) -> String {
        crate::protocol::feed_url(self.base_url(), slug)
    }
}
