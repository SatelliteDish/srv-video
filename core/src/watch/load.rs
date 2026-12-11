//! Loading a feed as a particular account, so members-only feeds work. Every client that signs
//! in goes through this, as what a host serves depends on who asks.
use std::fmt;

use crate::{
    Error,
    account::Account,
    api::ApiClient,
    feed::Feed,
};

use super::fetch_feed;

/// Why a feed couldn't be loaded.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadError {
    /// A private feed, and no account to sign in with.
    SignIn,
    /// A private feed the account isn't on the list of.
    NotListed,
    Other(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SignIn => f.write_str("this feed is private: it needs an account on its list"),
            Self::NotListed => f.write_str("this feed is private, and this account isn't on its list"),
            Self::Other(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for LoadError {}

/// Whether a members-only feed was served with access tokens, i.e. to a member.
fn has_access_tokens(feed: &Feed) -> bool {
    feed.videos.iter().any(|v| v.src_set.iter().any(|s| s.url.contains("access=")))
}

/// Loads a feed. Members-only feeds are fetched again signed in (if there's an account), so
/// the host can include this account's access tokens. Returns the feed and whether the
/// account is a member.
pub async fn load_feed(url: &str, account: Option<Account>) -> Result<(Feed, bool), LoadError> {
    let signed_in = async |account: Account| ApiClient::for_url(url, account)?.fetch_feed(url).await;
    match fetch_feed(url).await {
        Ok(feed) if !feed.access.members_only() => Ok((feed, false)),
        // A teaser: public, but only members get video links that work.
        Ok(teaser) => match account {
            None => Ok((teaser, false)),
            Some(account) => match signed_in(account).await {
                Ok(feed) => {
                    let member = has_access_tokens(&feed) || feed.videos.is_empty();
                    Ok((feed, member))
                }
                Err(Error::Forbidden(_) | Error::Unauthorized(_)) => Ok((teaser, false)),
                Err(e) => Err(LoadError::Other(e.to_string())),
            },
        },
        Err(Error::Unauthorized(_)) => match account {
            None => Err(LoadError::SignIn),
            Some(account) => match signed_in(account).await {
                Ok(feed) => Ok((feed, true)),
                Err(Error::Forbidden(_)) => Err(LoadError::NotListed),
                Err(e) => Err(LoadError::Other(e.to_string())),
            },
        },
        Err(e) => Err(LoadError::Other(e.to_string())),
    }
}
