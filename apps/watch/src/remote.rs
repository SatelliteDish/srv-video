//! Reaching a video's host: signing in if there's an account, and finding what a link points at.
use anyhow::{Context as _, Result, bail};
use srv_core::{
    account::{Account, profiles::Profiles},
    api::ApiClient,
    feed::{Feed, VideoPost, VideoRef},
    watch::load::{LoadError, load_feed},
};

/// The active account. Watching never creates one.
pub fn active_account() -> Result<Option<Account>> {
    Ok(Profiles::open()?.active()?)
}

/// The active account, for what can't be done without one.
pub fn require_account() -> Result<Account> {
    active_account()?.context("this needs an account: create one with `srv-watch account new`")
}

/// A client for whichever host serves `url`, signed in as the active account.
pub fn client_for(url: &str) -> Result<ApiClient> {
    Ok(ApiClient::for_url(url, require_account()?)?)
}

/// A feed as the active account sees it, and whether that account is a member of it.
pub async fn load(url: &str) -> Result<(Feed, bool)> {
    load_feed(url, active_account()?).await.map_err(|e| match e {
        LoadError::SignIn => anyhow::anyhow!("{e}. Create one with `srv-watch account new`, then give its owner your fingerprint"),
        LoadError::NotListed => anyhow::anyhow!("{e}. Send its owner your fingerprint (`srv-watch account`)"),
        LoadError::Other(_) => anyhow::anyhow!("{e}"),
    })
}

/// Fails for a video only members can watch, when this account isn't one.
pub fn ensure_watchable(feed: &Feed, member: bool) -> Result<()> {
    if feed.access.members_only() && !member {
        bail!("only members of this feed can watch its videos. Send its owner your fingerprint (`srv-watch account`), and use that account");
    }
    Ok(())
}

/// What a video link points at.
pub struct Linked {
    pub feed_url: String,
    pub feed: Feed,
    pub member: bool,
    pub post: VideoPost,
}

impl Linked {
    pub fn guid(&self) -> &str {
        self.post.guid.as_deref().unwrap_or_default()
    }

    pub fn ensure_watchable(&self) -> Result<()> {
        ensure_watchable(&self.feed, self.member)
    }
}

pub async fn resolve(link: &str) -> Result<Linked> {
    let Ok(link) = VideoRef::parse(link) else {
        bail!("\"{link}\" isn't an srv video link: it should be a feed URL, #, then the video's id");
    };
    let (feed, member) = load(&link.feed_url).await?;
    let post = feed.video(&link.guid).with_context(|| format!("{} has no video \"{}\"", link.feed_url, link.guid))?.clone();
    Ok(Linked { feed_url: link.feed_url, feed, member, post })
}
