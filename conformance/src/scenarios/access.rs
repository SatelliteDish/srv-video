//! Block lists, private feeds and teasers.
use anyhow::{Context as _, Result, ensure};
use reqwest::StatusCode;
use serde_json::json;
use srv_core::feed::Access;
use std::sync::Arc;

use crate::{check_eq, harness::{Ctx, account, playlist_links}};

pub async fn blocked_accounts_cant_interact_and_are_hidden(ctx: Arc<Ctx>) -> Result<()> {
    let (owner, slug, id) = ctx.published_video().await?;
    let alice = account("Alice").await?;
    let (token, bob) = (ctx.login(&alice).await?, ctx.login(&account("Bob").await?).await?);
    let comments = format!("/api/v1/videos/{id}/comments");
    ctx.post(&comments).token(&token).json(&ctx.comment(&alice, &id, None, "before")).send().await?.ok()?;

    // Only the owner or an admin manages lists.
    ctx.set_list(&bob, &slug, "block", &[&alice]).await?.expect(StatusCode::FORBIDDEN)?;
    ctx.set_list(&owner, &slug, "nonsense", &[&alice]).await?.expect(StatusCode::BAD_REQUEST)?;
    let lists = ctx.set_list(&owner, &slug, "block", &[&alice]).await?.ok()?.json()?;
    check_eq!(lists["block"], json!([{ "fingerprint": alice.fingerprint(), "note": "conformance" }]), "the block list");
    check_eq!(lists["allow"], json!([]), "the allow list");

    ctx.post(&comments).token(&token).json(&ctx.comment(&alice, &id, None, "after")).send().await?.expect(StatusCode::FORBIDDEN)?;
    let rating = ctx.rate_video(&alice, &id, Some("like")).await;
    ctx.put(&format!("/api/v1/videos/{id}/rating")).token(&token).json(&rating).send().await?.expect(StatusCode::FORBIDDEN)?;
    check_eq!(ctx.get(&comments).send().await?.ok()?.json()?, json!([]), "their comments while blocked");
    // Watching still works: blocking only stops interaction.
    ctx.get(&ctx.feed(&slug, None).await?.videos[0].src_set[0].url).send().await?.ok()?;

    ctx.set_list(&owner, &slug, "block", &[]).await?.ok()?;
    check_eq!(ctx.get(&comments).send().await?.ok()?.json()?.as_array().map(Vec::len), Some(1), "their comments once unblocked");
    Ok(())
}

pub async fn private_feeds_are_for_members(ctx: Arc<Ctx>) -> Result<()> {
    let (owner, slug, id) = ctx.published_video().await?;
    let member = account("Member").await?;
    let (member_token, bob) = (ctx.login(&member).await?, ctx.login(&account("Bob").await?).await?);
    ctx.set_access(&owner, &slug, "secret").await?.expect(StatusCode::BAD_REQUEST)?;
    ctx.set_access(&bob, &slug, "private").await?.expect(StatusCode::FORBIDDEN)?;
    check_eq!(ctx.set_access(&owner, &slug, "private").await?.ok()?.json()?["access"], json!("private"), "the new mode");
    ctx.set_list(&owner, &slug, "allow", &[&member]).await?.ok()?;
    let feed_uri = format!("/feeds/{slug}.xml");

    // The feed: anonymous → sign in, unlisted → no, listed or owner → yes, with tokens.
    ctx.get(&feed_uri).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    ctx.get(&feed_uri).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.get(&feed_uri).token(&owner).send().await?.ok()?;
    let res = ctx.get(&feed_uri).token(&member_token).send().await?.ok()?;
    check_eq!(res.header("cache-control"), Some("private, no-store"), "the caching of a personal feed");
    let feed = srv_core::feed::Feed::from_xml(&res.body)?;
    check_eq!(feed.access, Access::Private, "the feed's access");
    let post = &feed.videos[0];
    let stream = post.src_set[0].url.clone();
    // Clients spot membership by this, and players can't send headers, so the URL has to carry it.
    ensure!(stream.contains("access="), "a member's stream URL has no token: {stream}");

    // The stream works with the token, and not without.
    ctx.get(&stream).header("range", "bytes=0-9").send().await?.expect(StatusCode::PARTIAL_CONTENT)?;
    ctx.get(&format!("/stream/{id}")).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    // A login token isn't an access token.
    ctx.get(&format!("/stream/{id}?access={member_token}")).send().await?.expect(StatusCode::UNAUTHORIZED)?;

    // Comments: members only, with the token from the feed or a login.
    ctx.get(post.comment_url.as_ref().context("no comments link")?).send().await?.ok()?;
    let bare = format!("/api/v1/videos/{id}/comments");
    ctx.get(&bare).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    ctx.get(&bare).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;

    // The lists survive changing modes.
    check_eq!(ctx.get(&format!("/api/v1/feeds/{slug}/access")).token(&owner).send().await?.ok()?.json()?["allow"].as_array().map(Vec::len), Some(1), "the allow list");

    // Removing a member stops their token at once.
    ctx.set_list(&owner, &slug, "allow", &[]).await?.ok()?;
    ctx.get(&stream).send().await?.expect(StatusCode::FORBIDDEN)?;
    Ok(())
}

pub async fn teasers_show_the_feed_but_not_the_videos(ctx: Arc<Ctx>) -> Result<()> {
    let (owner, slug, id) = ctx.published_video().await?;
    let member = account("Member").await?;
    let (member_token, bob) = (ctx.login(&member).await?, ctx.login(&account("Bob").await?).await?);
    ctx.set_access(&owner, &slug, "teaser").await?.ok()?;
    ctx.set_list(&owner, &slug, "allow", &[&member]).await?.ok()?;

    let feed = ctx.feed(&slug, None).await?;
    check_eq!(feed.access, Access::Teaser, "the feed's access");
    check_eq!(feed.videos[0].meta.title, "Clip", "the visible title");
    ensure!(!feed.videos[0].src_set[0].url.contains("access="), "anonymous viewers got a token");
    ctx.get(&format!("/stream/{id}")).send().await?.expect(StatusCode::UNAUTHORIZED)?;

    // Signed in but not listed: the same public teaser, and still no video.
    let theirs = ctx.feed(&slug, Some(&bob)).await?;
    ensure!(!theirs.videos[0].src_set[0].url.contains("access="), "someone unlisted got a token");
    ctx.get(&format!("/stream/{id}")).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;

    let theirs = ctx.feed(&slug, Some(&member_token)).await?;
    let url = &theirs.videos[0].src_set[0].url;
    ensure!(url.contains("access="), "a member got no token: {url}");
    ctx.get(url).header("range", "bytes=0-9").send().await?.expect(StatusCode::PARTIAL_CONTENT)?;

    let lists = ctx.get(&format!("/api/v1/feeds/{slug}/access")).token(&owner).send().await?.ok()?.json()?;
    check_eq!(lists["access"], json!("teaser"), "the mode");
    Ok(())
}

pub async fn scaled_video_follows_the_feeds_access_rules(ctx: Arc<Ctx>) -> Result<()> {
    let (owner, slug, id) = ctx.published_video().await?;
    let member = account("Member").await?;
    let member_token = ctx.login(&member).await?;
    ctx.set_access(&owner, &slug, "private").await?.ok()?;
    ctx.set_list(&owner, &slug, "allow", &[&member]).await?.ok()?;

    // Without a token, nothing.
    for uri in [format!("/stream/{id}/hls"), format!("/stream/{id}/hls?d=1280x720")] {
        ctx.get(&uri).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    }

    // A member follows the token from the feed, through the playlists, to a segment.
    let feed = ctx.feed(&slug, Some(&member_token)).await?;
    let hls = feed.videos[0].src_set.iter().find(|s| s.is_dynamic()).context("no scalable source")?.url.clone();
    let res = ctx.get(&hls).send().await?.ok()?;
    check_eq!(res.header("cache-control"), Some("private, no-store"), "the caching of a personal playlist");
    let media = playlist_links(&hls, &res.text())?.pop().context("the playlist lists nothing")?;
    let segment = playlist_links(&media, &ctx.get(&media).send().await?.ok()?.text())?.pop().context("the playlist has no segments")?;
    ctx.get(&segment).send().await?.ok()?;

    // Removed members lose access at once, even to what's already been encoded, unless the host
    // signs links to it. They can't get new ones, though.
    ctx.set_list(&owner, &slug, "allow", &[]).await?.ok()?;
    ctx.get(&hls).send().await?.expect(StatusCode::FORBIDDEN)?;
    if !ctx.host.signed_media {
        ctx.get(&segment).send().await?.expect(StatusCode::FORBIDDEN)?;
    }
    Ok(())
}
