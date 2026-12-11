//! What's needed to check a host without managing it: the address of a feed, as any viewer has. The
//! feed can be on anything, even a site that only serves files.
use anyhow::{Context as _, Result, ensure};
use reqwest::Url;
use rsa::RsaPrivateKey;
use srv_core::{
    account::Account,
    feed::{Feed, VideoPost},
};
use std::sync::Arc;

use crate::harness::{Ctx, Host, parse_feed};

pub struct Subject {
    pub ctx: Ctx,
    /// A public feed with at least one video.
    pub feed: String,
    /// A private or teaser feed on the same host, and an account on its list.
    pub members: Option<(String, Account)>,
    /// Accounts the host has never seen.
    pub alice: Account,
    pub bob: Account,
}

impl Subject {
    pub async fn new(host: Arc<Host>, feed: String, members: Option<(String, Account)>) -> Result<Self> {
        Ok(Self { ctx: Ctx::new(host), feed, members, alice: full_size_account("Alice").await?, bob: full_size_account("Bob").await? })
    }

    /// Publishes what's needed on a host that can be managed. `ctx` is what removes it again.
    pub async fn published(ctx: &Ctx) -> Result<Self> {
        let (token, slug, _) = ctx.published_video().await?;
        let (_, members_slug, _) = ctx.published_video().await?;
        let member = full_size_account("Member").await?;
        ctx.set_access(&token, &members_slug, "private").await?.ok()?;
        ctx.set_list(&token, &members_slug, "allow", &[&member]).await?.ok()?;
        let url = |slug: &str| ctx.url(&format!("/feeds/{slug}.xml"));
        Self::new(ctx.host.clone(), url(&slug), Some((url(&members_slug), member))).await
    }

    /// The public feed, which has to have nothing wrong with it.
    pub async fn feed(&self) -> Result<Feed> {
        let feed = parse_feed(&self.ctx.get(&self.feed).send().await?.ok()?.body)?;
        ensure!(feed.access == srv_core::feed::Access::Public, "this is a {} feed, and the one to check has to be public", feed.access);
        Ok(feed)
    }

    /// The newest video, which is the one that gets checked.
    pub async fn video(&self) -> Result<VideoPost> {
        self.feed().await?.videos.into_iter().next().context("the feed has no videos, so there's nothing to check")
    }
}

/// Where a host's routes start, found from the address of something on it as clients do. Spelled out
/// rather than taken from `srv-core`, as routes are.
pub fn base_of(url: &Url) -> Url {
    let path = url.path();
    let end = path.rfind("/api/v1/").or_else(|| path.rfind("/feeds/")).unwrap_or(0);
    let mut base = url.clone();
    base.set_path(&path[..end]);
    base.set_query(None);
    base.set_fragment(None);
    base
}

/// With the size of key real accounts have, as a host can refuse smaller ones.
async fn full_size_account(name: &str) -> Result<Account> {
    let name = name.to_string();
    tokio::task::spawn_blocking(move || {
        let mut account = Account::from_key(RsaPrivateKey::new(&mut rand::thread_rng(), 2048)?);
        account.username = Some(format!("Conformance {name}"));
        Ok(account)
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_where_a_host_starts() {
        for (url, base) in [
            ("https://a.example/feeds/x.xml", "https://a.example/"),
            ("https://a.example/video/feeds/x.xml?access=1#v", "https://a.example/video"),
            ("https://a.example:8443/anywhere/cats.xml", "https://a.example:8443/"),
        ] {
            assert_eq!(base_of(&Url::parse(url).unwrap()).as_str(), base, "{url}");
        }
    }
}
