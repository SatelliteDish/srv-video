//! Checks that work from a feed's address, as any viewer has, so they need no way to manage the host.
//! One layer of the spec at a time: a host only has to do the first.
use anyhow::{Context as _, Result, ensure};
use reqwest::StatusCode;
use serde_json::{Value, json};
use srv_core::feed::{Access, VideoPost, VideoSource, reference::is_web_url};
use std::{collections::HashSet, sync::Arc};

use super::Outcome;
use crate::{check_eq, harness::playlist_links, subject::Subject};

const ALLOW_ORIGIN: &str = "access-control-allow-origin";
const ELSEWHERE: &str = "https://another-site.example";
/// More than any playlist needs.
const MAX_PLAYLIST_BYTES: usize = 1024 * 1024;

const CHECKED: Result<Outcome> = Ok(Outcome::Checked);

// ---- Feeds ----

pub async fn feed_follows_the_format(subject: Arc<Subject>) -> Result<Outcome> {
    let feed = subject.feed().await?;
    ensure!(!feed.title.is_empty(), "the feed has no title");
    ensure!(!feed.videos.is_empty(), "the feed has no videos, so there's nothing to check");
    for url in feed.image.iter().chain(&feed.related) {
        ensure!(is_web_url(url), "the feed links to \"{url}\", which isn't a whole web address");
    }
    for video in &feed.videos {
        let title = &video.meta.title;
        let links = [&video.meta.thumbnail, &video.comment_url, &video.rating_url, &video.views_url].into_iter().flatten();
        for url in links.chain(video.src_set.iter().map(|s| &s.url)).chain(&video.meta.related) {
            ensure!(is_web_url(url), "\"{title}\" links to \"{url}\", which isn't a whole web address");
        }
    }
    CHECKED
}

pub async fn videos_can_be_linked_to(subject: Arc<Subject>) -> Result<Outcome> {
    let mut seen = HashSet::new();
    for video in subject.feed().await?.videos {
        ensure!(video.link(&subject.feed).is_some(), "\"{}\" needs a <guid> without spaces", video.meta.title);
        ensure!(seen.insert(video.guid.clone()), "two videos have the <guid> {:?}", video.guid.unwrap_or_default());
    }
    CHECKED
}

pub async fn the_first_source_is_the_video(subject: Arc<Subject>) -> Result<Outcome> {
    let source = &subject.video().await?.src_set[0];
    ensure!(!source.is_dynamic(), "the first source has to be a video file, not a playlist");
    plays(&subject, source).await?;
    CHECKED
}

/// Fetches the start and some of the middle, as seeking does.
async fn plays(subject: &Subject, source: &VideoSource) -> Result<()> {
    for range in ["bytes=0-99", "bytes=100-199"] {
        let part = subject.ctx.get(&source.url).header("range", range).send_up_to(100).await?;
        ensure!(part.status != StatusCode::OK, "{} ignores Range, so players can't seek", source.url);
        let part = part.expect(StatusCode::PARTIAL_CONTENT)?;
        check_eq!(part.body.len(), 100, "how much {range} gave");
        let expected = range.replace('=', " ");
        ensure!(part.header("content-range").is_some_and(|r| r.starts_with(&expected)), "{range} gave the range {:?}", part.header("content-range"));
    }
    Ok(())
}

pub async fn scaled_sources_list_their_sizes(subject: Arc<Subject>) -> Result<Outcome> {
    let video = subject.video().await?;
    let Some(source) = video.src_set.iter().find(|s| s.is_dynamic()) else { return Ok(Outcome::NotOffered("no HLS source")) };
    let listing = subject.ctx.get(&source.url).send_up_to(MAX_PLAYLIST_BYTES).await?.ok()?.text();
    ensure!(listing.starts_with("#EXTM3U"), "{} isn't a playlist", source.url);
    let size = listing
        .split("RESOLUTION=")
        .nth(1)
        .and_then(|rest| rest.split([',', '\r', '\n']).next()?.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let (width, height) = size.with_context(|| format!("no sizes are listed at {}", source.url))?;

    let at = source.at_dimensions(width, height);
    let media = subject.ctx.get(&at).send_up_to(MAX_PLAYLIST_BYTES).await?.ok()?.text();
    ensure!(media.contains("#EXTINF"), "{at} should be a playlist of just that size");
    let segment = playlist_links(&at, &media)?.into_iter().next().context("the playlist has no segments")?;
    ensure!(!subject.ctx.get(&segment).send_up_to(100).await?.ok()?.body.is_empty(), "the first segment is empty");
    CHECKED
}

/// A page only has to show a video file, which browsers always allow, but has to read the rest itself.
pub async fn other_sites_can_show_it(subject: Arc<Subject>) -> Result<Outcome> {
    let video = subject.video().await?;
    let playlist = video.src_set.iter().find(|s| s.is_dynamic()).map(|s| &s.url);
    for url in [&subject.feed].into_iter().chain(playlist) {
        let res = subject.ctx.get(url).header("origin", ELSEWHERE).send_up_to(0).await?.ok()?;
        check_eq!(res.header(ALLOW_ORIGIN), Some("*"), "{ALLOW_ORIGIN} on {url}");
    }
    CHECKED
}

// ---- Accounts ----

pub async fn anyone_can_log_in(subject: Arc<Subject>) -> Result<Outcome> {
    let ctx = &subject.ctx;
    let login = ctx.login_for(&subject.alice, &ctx.audience()).await?.ok()?.json()?;
    check_eq!(login["fingerprint"], json!(subject.alice.fingerprint()), "whose login it is");
    check_eq!(login["is_admin"], json!(false), "whether a new account is an admin");
    ensure!(login["token"].is_string() && login["expires_at"].is_u64(), "a login needs a token and expires_at");
    CHECKED
}

pub async fn logins_cant_be_reused(subject: Arc<Subject>) -> Result<Outcome> {
    let ctx = &subject.ctx;
    // Another host passing on what was signed for it, then someone who saw a login repeating it.
    ctx.login_for(&subject.alice, "another-host.example").await?.expect(StatusCode::UNAUTHORIZED)?;
    let body = ctx.signed_challenge(&subject.alice, &ctx.audience()).await?;
    ctx.post("/api/v1/auth/token").json(&body).send().await?.ok()?;
    ctx.post("/api/v1/auth/token").json(&body).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    CHECKED
}

pub async fn members_feeds_are_for_members(subject: Arc<Subject>) -> Result<Outcome> {
    let Some((url, member)) = &subject.members else { return Ok(Outcome::NotOffered("no --members-feed to check")) };
    let ctx = &subject.ctx;
    let unlocked = |video: &VideoPost| video.src_set.iter().any(|s| s.url.contains("access="));

    // A private feed is refused, and a teaser is there without any way to watch.
    for (token, refusal) in [(None, StatusCode::UNAUTHORIZED), (Some(ctx.login(&subject.bob).await?), StatusCode::FORBIDDEN)] {
        let mut req = ctx.get(url);
        if let Some(token) = &token {
            req = req.token(token);
        }
        let res = req.send().await?;
        if res.status != StatusCode::OK {
            res.expect(refusal)?;
            continue;
        }
        let feed = crate::harness::parse_feed(&res.body)?;
        ensure!(feed.access == Access::Teaser, "someone who isn't a member was given a {} feed", feed.access);
        let video = feed.videos.first().context("the members' feed has no videos")?;
        ensure!(!unlocked(video), "someone who isn't a member was given an access token");
        ctx.get(&video.src_set[0].url).send_up_to(0).await?.expect(StatusCode::UNAUTHORIZED)?;
    }

    let res = ctx.get(url).token(&ctx.login(member).await?).send().await?.ok()?;
    let feed = crate::harness::parse_feed(&res.body)?;
    ensure!(feed.access.members_only(), "the members' feed says it's public");
    let video = feed.videos.first().context("the members' feed has no videos")?;
    // Players can't send headers, so the link has to be enough. Clients spot members by it, too.
    ensure!(unlocked(video), "a member's links need an access= token: {}", video.src_set[0].url);
    plays(&subject, &video.src_set[0]).await?;
    CHECKED
}

// ---- Interaction ----

fn list(value: &Value) -> Result<&Vec<Value>> {
    value.as_array().context("comments should be a list")
}

pub async fn comments_can_be_left_and_removed(subject: Arc<Subject>) -> Result<Outcome> {
    let video = subject.video().await?;
    let Some(url) = &video.comment_url else { return Ok(Outcome::NotOffered("no comments link")) };
    let id = video.guid.context("the video has no <guid>")?;
    let ctx = &subject.ctx;
    let (alice, bob) = (ctx.login(&subject.alice).await?, ctx.login(&subject.bob).await?);

    let mut forged = ctx.comment(&subject.alice, &id, None, "A conformance check");
    forged["body"] = json!("Something else");
    ctx.post(url).token(&alice).json(&forged).send().await?.expect(StatusCode::BAD_REQUEST)?;
    let body = ctx.comment(&subject.alice, &id, None, "A conformance check");
    ctx.post(url).json(&body).send().await?.expect(StatusCode::UNAUTHORIZED)?;

    let top = ctx.post(url).token(&alice).json(&body).send().await?.ok()?.json()?;
    let top_id = top["id"].as_str().context("a comment needs an id")?.to_string();
    let delete = |id: &str, token: &str| ctx.delete(&format!("/api/v1/comments/{id}")).token(token);
    let check = async {
        let reply = ctx.comment(&subject.bob, &id, Some(&top_id), "A reply");
        let reply = ctx.post(url).token(&bob).json(&reply).send().await?.ok()?.json()?;
        let reply_id = reply["id"].as_str().context("a reply needs an id")?;

        let listed = ctx.get(url).send().await?.ok()?.json()?;
        let at = list(&listed)?.iter().position(|c| c["id"] == json!(top_id)).context("the comment isn't listed")?;
        let comment = &list(&listed)?[at];
        check_eq!(list(&listed)?.get(at + 1).map(|c| &c["id"]), Some(&json!(reply_id)), "what follows a comment with a reply");
        check_eq!(comment["author"], json!(subject.alice.fingerprint()), "the comment's author");
        // What anyone needs to check it for themselves.
        for (field, name) in [("signature", "signature"), ("public_key", "public_key"), ("audience", "audience"), ("created_at", "created_at"), ("body", "body"), ("name", "signed_name")] {
            check_eq!(comment[name], body[field], "the comment's {name}");
        }

        delete(&top_id, &bob).send().await?.expect(StatusCode::FORBIDDEN)?;
        delete(reply_id, &bob).send().await?.expect(StatusCode::NO_CONTENT)
    }
    .await;
    // Whatever happened, this shouldn't be left on someone's video. It takes any reply with it.
    let removed = delete(&top_id, &alice).send().await?;
    check?;
    removed.expect(StatusCode::NO_CONTENT)?;
    let listed = ctx.get(url).send().await?.ok()?.json()?;
    ensure!(!list(&listed)?.iter().any(|c| c["id"] == json!(top_id)), "a deleted comment is still listed");
    CHECKED
}

pub async fn ratings_can_be_set_and_cleared(subject: Arc<Subject>) -> Result<Outcome> {
    let video = subject.video().await?;
    let Some(url) = &video.rating_url else { return Ok(Outcome::NotOffered("no ratings link")) };
    let id = video.guid.context("the video has no <guid>")?;
    let ctx = &subject.ctx;
    let token = ctx.login(&subject.alice).await?;

    let mut forged = ctx.rate_video(&subject.alice, &id, Some("like")).await;
    forged["vote"] = json!("dislike");
    ctx.put(url).token(&token).json(&forged).send().await?.expect(StatusCode::BAD_REQUEST)?;

    let like = ctx.rate_video(&subject.alice, &id, Some("like")).await;
    let liked = ctx.put(url).token(&token).json(&like).send().await?.ok()?.json()?;
    // Cleared before looking at the answer, so as not to leave it there.
    let clear = ctx.rate_video(&subject.alice, &id, None).await;
    let cleared = ctx.put(url).token(&token).json(&clear).send().await?.ok()?.json()?;
    check_eq!(liked["mine"], json!("like"), "your rating once set");
    ensure!(liked["likes"].as_u64() >= Some(1) && liked["dislikes"].is_u64(), "ratings need likes and dislikes, got {liked}");
    check_eq!(cleared["mine"], Value::Null, "your rating once cleared");

    let anyone = ctx.get(url).send().await?.ok()?.json()?;
    ensure!(anyone["likes"].is_u64() && anyone["mine"].is_null(), "without a login, ratings should have no rating of yours, got {anyone}");
    CHECKED
}

pub async fn views_can_be_counted(subject: Arc<Subject>) -> Result<Outcome> {
    let video = subject.video().await?;
    let Some(url) = &video.views_url else { return Ok(Outcome::NotOffered("no views link")) };
    let before = subject.ctx.get(url).send().await?.ok()?.json()?["views"].as_u64().context("no views")?;
    let after = subject.ctx.post(url).send().await?.ok()?.json()?["views"].as_u64().context("no views")?;
    // Someone else can be watching too.
    ensure!(after > before, "counting a view took it from {before} to {after}");
    CHECKED
}
