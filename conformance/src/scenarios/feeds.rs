//! Creating, editing and removing feeds.
use anyhow::{Context as _, Result, ensure};
use reqwest::StatusCode;
use serde_json::json;
use srv_core::account;
use std::sync::Arc;

use crate::{check_eq, harness::{Ctx, PNG, account}};

pub async fn only_admins_create_feeds_for_themselves(ctx: Arc<Ctx>) -> Result<()> {
    let bob = account("Bob").await?;
    let (admin, bob_token) = (ctx.admin_token().await?, ctx.login(&bob).await?);

    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    ctx.create_feed(&admin, ctx.admin(), &slug).await?.expect(StatusCode::CONFLICT)?;
    ctx.create_feed(&admin, &bob, &format!("{slug}-theirs")).await?.expect(StatusCode::FORBIDDEN)?;
    ctx.create_feed(&bob_token, &bob, &format!("{slug}-mine")).await?.expect(StatusCode::FORBIDDEN)?;

    let mine = ctx.get("/api/v1/feeds").token(&admin).send().await?.ok()?.json()?;
    ensure!(mine.as_array().is_some_and(|feeds| feeds.iter().any(|f| f["slug"] == slug.as_str())), "{slug} isn't in {mine}");
    check_eq!(ctx.get("/api/v1/feeds").token(&bob_token).send().await?.ok()?.json()?, json!([]), "the feeds of someone with none");
    Ok(())
}

pub async fn owners_edit_and_remove_feeds(ctx: Arc<Ctx>) -> Result<()> {
    let bob = ctx.login(&account("Bob").await?).await?;
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let uri = format!("/api/v1/feeds/{slug}");

    let created = ctx.get(&uri).token(&admin).send().await?.ok()?.json()?;
    check_eq!(created["owner"], json!(ctx.admin().fingerprint()), "a new feed's owner");
    check_eq!(created["access"], json!("public"), "a new feed's access");
    check_eq!(created["has_image_file"], json!(false), "a new feed's image");

    let fields = json!({ "title": "Renamed", "link": "https://x.example", "description": "d", "related": ["https://o.example/f.xml"] });
    ctx.put(&uri).token(&bob).json(&fields).send().await?.expect(StatusCode::FORBIDDEN)?;
    check_eq!(ctx.put(&uri).token(&admin).json(&fields).send().await?.ok()?.json()?["title"], json!("Renamed"), "the edited title");
    check_eq!(ctx.feed(&slug, None).await?.title, "Renamed", "the title viewers see");

    ctx.delete(&uri).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.delete(&uri).token(&admin).send().await?;
    let missing = ctx.get(&uri).token(&admin).send().await?.expect(StatusCode::NOT_FOUND)?;
    ensure!(missing.json()?["error"].is_string(), "errors should be {{\"error\": ...}}, got {}", missing.text());
    ctx.get(&format!("/feeds/{slug}.xml")).send().await?.expect(StatusCode::NOT_FOUND)?;
    Ok(())
}

pub async fn feeds_name_their_owner(ctx: Arc<Ctx>) -> Result<()> {
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let res = ctx.get(&format!("/feeds/{slug}.xml")).send().await?.ok()?;
    ensure!(res.header("content-type").is_some_and(|t| t.starts_with("application/rss+xml")), "feed type: {:?}", res.header("content-type"));
    let feed = ctx.feed(&slug, None).await?;
    let owner = feed.owner.as_ref().context("the feed has no owner")?;
    check_eq!(account::fingerprint(owner), ctx.admin().fingerprint(), "the key in the feed");
    Ok(())
}

pub async fn feeds_say_when_videos_were_uploaded(ctx: Arc<Ctx>) -> Result<()> {
    let before = srv_core::unix_now();
    let (token, slug, id) = ctx.published_video().await?;
    let xml = ctx.get(&format!("/feeds/{slug}.xml")).send().await?.ok()?.text();
    ensure!(xml.contains("<pubDate>"), "the feed has no pubDate: {xml}");
    let published = ctx.feed(&slug, None).await?.videos[0].published.context("the date can't be read")?;
    // The host's clock may not quite agree with this one.
    ensure!(published + 300 > before && published < srv_core::unix_now() + 300, "uploaded at {before}, but the feed says {published}");
    check_eq!(ctx.listed(&token, &slug, &id).await?["created_at"], serde_json::json!(published), "the same date for its owner");
    Ok(())
}

pub async fn feed_pictures(ctx: Arc<Ctx>) -> Result<()> {
    let bob = ctx.login(&account("Bob").await?).await?;
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let uri = format!("/api/v1/feeds/{slug}/image");

    ctx.put(&uri).token(&bob).bytes(PNG.to_vec()).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.put(&uri).token(&admin).bytes(b"not an image".to_vec()).send().await?.expect(StatusCode::BAD_REQUEST)?;
    let info = ctx.put(&uri).token(&admin).bytes(PNG.to_vec()).send().await?.ok()?.json()?;
    check_eq!(info["has_image_file"], json!(true), "after setting a picture");

    // Linked from the feed, and served publicly from there.
    let image = ctx.feed(&slug, None).await?.image.context("the feed links no picture")?;
    let res = ctx.get(&image).send().await?.ok()?;
    check_eq!(res.header("content-type"), Some("image/png"), "the picture's type");
    check_eq!(res.body, PNG, "the picture");

    check_eq!(ctx.delete(&uri).token(&admin).send().await?.ok()?.json()?["has_image_file"], json!(false), "after removing it");
    ctx.get(&image).send().await?.expect(StatusCode::NOT_FOUND)?;
    Ok(())
}
