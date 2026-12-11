//! Comments, ratings and views.
use anyhow::{Context as _, Result, ensure};
use reqwest::StatusCode;
use serde_json::{Value, json};
use srv_core::{api::social::Comment, unix_now};
use std::sync::Arc;

use crate::{check_eq, harness::{Ctx, account}};

/// The links a video's post gives: `(comments, rating, views)`.
async fn links(ctx: &Ctx, slug: &str) -> Result<(String, String, String)> {
    let feed = ctx.feed(slug, None).await?;
    let post = feed.videos.first().context("the feed has no videos")?;
    let link = |url: &Option<String>, name: &str| url.clone().with_context(|| format!("the post has no {name} link"));
    Ok((link(&post.comment_url, "comments")?, link(&post.rating_url, "ratings")?, link(&post.views_url, "views")?))
}

pub async fn comments_are_signed_and_follow_renames(ctx: Arc<Ctx>) -> Result<()> {
    let (owner, slug, id) = ctx.published_video().await?;
    let (comments, _, _) = links(&ctx, &slug).await?;
    let mut alice = account("Alice").await?;
    let token = ctx.login(&alice).await?;
    let bob = ctx.login(&account("Bob").await?).await?;
    let first = ctx.comment(&alice, &id, None, "héllo 😀\nsecond line");

    // Logging in is required, as the key that signed it.
    ctx.post(&comments).json(&first).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    ctx.post(&comments).token(&bob).json(&first).send().await?.expect(StatusCode::FORBIDDEN)?;
    // Altered after signing.
    let mut tampered = first.clone();
    tampered["body"] = "goodbye".into();
    ctx.post(&comments).token(&token).json(&tampered).send().await?.expect(StatusCode::BAD_REQUEST)?;
    // Signed for another host.
    let elsewhere = ctx.comment_at(&alice, "evil.example", &id, None, "hello", unix_now());
    ctx.post(&comments).token(&token).json(&elsewhere).send().await?.expect(StatusCode::BAD_REQUEST)?;
    // Signed for another host on the same origin.
    let beside = ctx.comment_at(&alice, &format!("{}/another-host", ctx.audience()), &id, None, "hello", unix_now());
    ctx.post(&comments).token(&token).json(&beside).send().await?.expect(StatusCode::BAD_REQUEST)?;
    // Signed with a clock far off.
    let old = ctx.comment_at(&alice, &ctx.audience(), &id, None, "hello", unix_now() - 3600);
    ctx.post(&comments).token(&token).json(&old).send().await?.expect(StatusCode::BAD_REQUEST)?;

    let posted = ctx.post(&comments).token(&token).json(&first).send().await?.ok()?.json()?;
    check_eq!(posted["body"], json!("héllo 😀\nsecond line"), "the comment's body");
    ctx.post(&comments).token(&token).json(&first).send().await?.expect(StatusCode::CONFLICT)?; // replayed

    alice.username = Some("Alicia".into());
    let second = ctx.comment(&alice, &id, None, "renamed");
    ctx.post(&comments).token(&token).json(&second).send().await?.ok()?;

    // Public, every comment shows the latest name, and each can be checked by anyone.
    let list: Vec<Comment> = serde_json::from_slice(&ctx.get(&comments).send().await?.ok()?.body)?;
    check_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["Alicia", "Alicia"], "the names");
    ensure!(list.iter().all(Comment::verify), "a comment's signature doesn't check out");

    // Only the author or the feed's owner can delete.
    let uri = |cid: &str| format!("/api/v1/comments/{cid}");
    ctx.delete(&uri(&list[0].id)).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.delete(&uri(&list[0].id)).token(&token).send().await?.expect(StatusCode::NO_CONTENT)?;
    ctx.delete(&uri(&list[1].id)).token(&owner).send().await?.expect(StatusCode::NO_CONTENT)?;
    check_eq!(ctx.get(&comments).send().await?.ok()?.json()?, json!([]), "the comments after deleting them");
    Ok(())
}

pub async fn replies_go_one_level_deep(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, id) = ctx.published_video().await?;
    let (comments, _, _) = links(&ctx, &slug).await?;
    let alice = account("Alice").await?;
    let token = ctx.login(&alice).await?;

    let top = ctx.post(&comments).token(&token).json(&ctx.comment(&alice, &id, None, "top")).send().await?.ok()?.json()?;
    let top_id = top["id"].as_str().context("no id")?;
    let reply = ctx.post(&comments).token(&token).json(&ctx.comment(&alice, &id, Some(top_id), "reply")).send().await?.ok()?.json()?;
    check_eq!(reply["parent"], json!(top_id), "the reply's parent");

    let deeper = ctx.comment(&alice, &id, reply["id"].as_str(), "deeper");
    ctx.post(&comments).token(&token).json(&deeper).send().await?.expect(StatusCode::BAD_REQUEST)?;

    let list = ctx.get(&comments).send().await?.ok()?.json()?;
    let bodies: Vec<_> = list.as_array().context("not a list")?.iter().map(|c| c["body"].clone()).collect();
    check_eq!(bodies, vec![json!("top"), json!("reply")], "replies follow their comment");

    let reply_id = reply["id"].as_str().context("no id")?;
    ctx.delete(&format!("/api/v1/comments/{reply_id}")).token(&token).send().await?.expect(StatusCode::NO_CONTENT)?;
    let list = ctx.get(&comments).send().await?.ok()?.json()?;
    check_eq!(list.as_array().map(Vec::len), Some(1), "the comments once the reply is deleted");
    Ok(())
}

pub async fn ratings_are_one_per_account(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, id) = ctx.published_video().await?;
    let (_, rating, _) = links(&ctx, &slug).await?;
    let alice = account("Alice").await?;
    let (token, bob) = (ctx.login(&alice).await?, ctx.login(&account("Bob").await?).await?);
    let summary = |likes: u64, dislikes: u64, mine: Value| json!({ "likes": likes, "dislikes": dislikes, "mine": mine });
    let rate = |vote| ctx.rate_video(&alice, &id, vote);

    let body = rate(Some("like")).await;
    check_eq!(ctx.put(&rating).token(&token).json(&body).send().await?.ok()?.json()?, summary(1, 0, "like".into()), "after liking");
    let body = rate(Some("like")).await;
    check_eq!(ctx.put(&rating).token(&token).json(&body).send().await?.ok()?.json()?, summary(1, 0, "like".into()), "after liking again");
    let body = rate(Some("dislike")).await;
    check_eq!(ctx.put(&rating).token(&token).json(&body).send().await?.ok()?.json()?, summary(0, 1, "dislike".into()), "after changing");

    // Anyone sees the counts; only you see yours.
    check_eq!(ctx.get(&rating).send().await?.ok()?.json()?, summary(0, 1, Value::Null), "the public view");
    check_eq!(ctx.get(&rating).token(&token).send().await?.ok()?.json()?["mine"], json!("dislike"), "your view");
    check_eq!(ctx.get(&rating).token(&bob).send().await?.ok()?.json()?["mine"], Value::Null, "someone else's view");

    // Someone's signed rating can't be sent under another login, or replayed once it's stale.
    let body = rate(None).await;
    ctx.put(&rating).token(&bob).json(&body).send().await?.expect(StatusCode::FORBIDDEN)?;
    let stale = ctx.rating(&alice, "srv-rating-v1", &id, Some("like"), srv_core::unix_now_ms() - 1000);
    let res = ctx.put(&rating).token(&token).json(&stale).send().await?;
    ensure!(res.status.is_client_error(), "a stale rating got {}", res.status);
    // Nor with a clock far off.
    let skewed = ctx.rating(&alice, "srv-rating-v1", &id, Some("like"), srv_core::unix_now_ms() - 3_600_000);
    ctx.put(&rating).token(&token).json(&skewed).send().await?.expect(StatusCode::BAD_REQUEST)?;

    let body = rate(None).await;
    check_eq!(ctx.put(&rating).token(&token).json(&body).send().await?.ok()?.json()?, summary(0, 0, Value::Null), "after clearing");
    Ok(())
}

pub async fn comments_can_be_rated(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, id) = ctx.published_video().await?;
    let (comments, _, _) = links(&ctx, &slug).await?;
    let alice = account("Alice").await?;
    let bob = account("Bob").await?;
    let (alice_token, bob_token) = (ctx.login(&alice).await?, ctx.login(&bob).await?);
    let comment = ctx.post(&comments).token(&alice_token).json(&ctx.comment(&alice, &id, None, "hi")).send().await?.ok()?.json()?;
    let cid = comment["id"].as_str().context("no id")?;
    let uri = format!("/api/v1/comments/{cid}/rating");

    let body = ctx.rate_comment(&bob, cid, Some("like")).await;
    check_eq!(ctx.put(&uri).token(&bob_token).json(&body).send().await?.ok()?.json()?, json!({ "likes": 1, "dislikes": 0, "mine": "like" }), "after liking");
    let body = ctx.rate_comment(&bob, cid, Some("dislike")).await;
    check_eq!(ctx.put(&uri).token(&bob_token).json(&body).send().await?.ok()?.json()?, json!({ "likes": 0, "dislikes": 1, "mine": "dislike" }), "after changing");

    // A rating of a video can't pass as a rating of a comment, and yours can't be sent by another.
    let wrong_kind = ctx.rate_video(&bob, cid, Some("like")).await;
    ctx.put(&uri).token(&bob_token).json(&wrong_kind).send().await?.expect(StatusCode::BAD_REQUEST)?;
    let body = ctx.rate_comment(&bob, cid, Some("like")).await;
    ctx.put(&uri).token(&alice_token).json(&body).send().await?.expect(StatusCode::FORBIDDEN)?;

    // Everyone sees the counts in the list; only Bob sees his choice.
    check_eq!(ctx.get(&comments).send().await?.ok()?.json()?[0]["rating"], json!({ "likes": 0, "dislikes": 1, "mine": null }), "the public view");
    check_eq!(ctx.get(&comments).token(&bob_token).send().await?.ok()?.json()?[0]["rating"]["mine"], json!("dislike"), "Bob's view");
    check_eq!(ctx.get(&comments).token(&alice_token).send().await?.ok()?.json()?[0]["rating"]["mine"], Value::Null, "Alice's view");
    Ok(())
}

pub async fn views_are_counted_without_a_login(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, _) = ctx.published_video().await?;
    let (_, _, views) = links(&ctx, &slug).await?;
    for expected in 1..=3 {
        check_eq!(ctx.post(&views).send().await?.ok()?.json()?["views"], json!(expected), "the count");
    }
    check_eq!(ctx.get(&views).send().await?.ok()?.json()?["views"], json!(3), "the count read back");
    ctx.post("/api/v1/videos/no-such-video/views").send().await?.expect(StatusCode::NOT_FOUND)?;
    Ok(())
}
