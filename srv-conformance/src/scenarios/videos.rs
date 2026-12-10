//! Uploading and managing videos.
use anyhow::{Context as _, Result, ensure};
use reqwest::StatusCode;
use serde_json::json;
use srv_core::protocol::MAX_IMAGE_BYTES;
use std::sync::Arc;

use crate::{check_eq, harness::{Ctx, PNG, account, fake_mp4, meta}};

pub async fn uploads_are_for_the_feeds_owner(ctx: Arc<Ctx>) -> Result<()> {
    let bob = ctx.login(&account("Bob").await?).await?;
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let meta = meta("Clip");
    let parts: &[(&str, &[u8])] = &[("meta", &meta), ("video", &ctx.host.clip)];
    ctx.upload_refused(&bob, &slug, parts, StatusCode::FORBIDDEN).await?;
    ctx.upload_refused(&admin, "no-such-feed", parts, StatusCode::NOT_FOUND).await?;
    Ok(())
}

pub async fn malformed_uploads_are_refused(ctx: Arc<Ctx>) -> Result<()> {
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let meta = meta("Clip");
    let clip: &[u8] = &ctx.host.clip;
    // Not a video at all.
    ctx.upload_refused(&admin, &slug, &[("meta", &meta), ("video", &[b'x'; 500])], StatusCode::BAD_REQUEST).await?;
    // Metadata has to come first.
    ctx.upload_refused(&admin, &slug, &[("video", clip), ("meta", &meta)], StatusCode::BAD_REQUEST).await?;
    // Parts missing.
    ctx.upload_refused(&admin, &slug, &[("meta", &meta)], StatusCode::BAD_REQUEST).await?;
    ctx.upload_refused(&admin, &slug, &[("video", clip)], StatusCode::BAD_REQUEST).await?;
    // Nothing partial was left behind.
    check_eq!(ctx.get(&format!("/api/v1/feeds/{slug}/videos")).token(&admin).send().await?.ok()?.json()?, json!([]), "the videos after failed uploads");
    Ok(())
}

pub async fn upload_list_edit_delete(ctx: Arc<Ctx>) -> Result<()> {
    let bob = ctx.login(&account("Bob").await?).await?;
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let meta = serde_json::to_vec(&json!({
        "title": "Kitten", "thumbnail": null, "description": "so small", "tags": ["cat"], "references": {}, "related": [],
    }))?;
    let res = ctx.upload_parts(&admin, &slug, &[("meta", &meta), ("thumbnail", PNG), ("video", &ctx.host.clip)]).await?.ok()?;
    let info = res.json()?;
    let id = info["id"].as_str().context("no id")?.to_string();
    check_eq!(info["has_thumbnail"], json!(true), "the thumbnail sent with the upload");
    ctx.until_ready(&admin, &slug, &id).await?;

    // In the public feed, with working links.
    let feed = ctx.feed(&slug, None).await?;
    let post = feed.videos.iter().find(|v| v.guid.as_deref() == Some(id.as_str())).context("the video isn't in its feed")?;
    check_eq!(post.meta.title, "Kitten", "the title in the feed");
    check_eq!(post.meta.tags, vec!["cat".to_string()], "the tags in the feed");
    check_eq!(post.src_set[0].mime, "video/mp4", "the first source's type");
    ctx.get(&post.src_set[0].url).send().await?.ok()?;
    let thumbnail = post.meta.thumbnail.as_ref().context("the post has no thumbnail")?;
    check_eq!(ctx.get(thumbnail).send().await?.ok()?.body, PNG, "the thumbnail");

    // Editing: all of the required fields, or nothing.
    let uri = format!("/api/v1/videos/{id}");
    let edit = json!({ "title": "Cat", "tags": [], "references": {}, "related": [] });
    ctx.put(&uri).token(&bob).json(&edit).send().await?.expect(StatusCode::FORBIDDEN)?;
    check_eq!(ctx.put(&uri).token(&admin).json(&edit).send().await?.ok()?.json()?["meta"]["title"], json!("Cat"), "the edited title");
    let partial = ctx.put(&uri).token(&admin).json(&json!({ "title": "x" })).send().await?;
    ensure!(partial.status.is_client_error(), "partial metadata was accepted: {}", partial.status);
    check_eq!(ctx.listed(&admin, &slug, &id).await?["meta"]["title"], json!("Cat"), "the title after a refused edit");

    ctx.delete(&uri).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.delete(&uri).token(&admin).send().await?.expect(StatusCode::NO_CONTENT)?;
    ctx.delete(&uri).token(&admin).send().await?.expect(StatusCode::NOT_FOUND)?;
    ensure!(ctx.feed(&slug, None).await?.videos.is_empty(), "a deleted video is still in its feed");
    ctx.get(&post.src_set[0].url).send().await?.expect(StatusCode::NOT_FOUND)?;
    Ok(())
}

pub async fn thumbnails_can_be_set_later(ctx: Arc<Ctx>) -> Result<()> {
    let bob = ctx.login(&account("Bob").await?).await?;
    let (admin, slug, id) = ctx.published_video().await?;
    check_eq!(ctx.listed(&admin, &slug, &id).await?["has_thumbnail"], json!(false), "before setting one");
    let uri = format!("/api/v1/videos/{id}/thumbnail");

    ctx.put(&uri).bytes(PNG.to_vec()).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    ctx.put(&uri).token(&bob).bytes(PNG.to_vec()).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.put(&uri).token(&admin).bytes(b"not an image".to_vec()).send().await?.expect(StatusCode::BAD_REQUEST)?;
    ctx.put("/api/v1/videos/no-such-video/thumbnail").token(&admin).bytes(PNG.to_vec()).send().await?.expect(StatusCode::NOT_FOUND)?;

    let huge = [PNG, &vec![0; MAX_IMAGE_BYTES + 1]].concat();
    ctx.put(&uri).token(&admin).bytes(huge).refused(StatusCode::PAYLOAD_TOO_LARGE).await?;
    check_eq!(ctx.listed(&admin, &slug, &id).await?["has_thumbnail"], json!(false), "after an oversized image");

    // Bigger than a typical request body limit, within the image limit.
    let large = [PNG, &vec![0; 512 * 1024]].concat();
    check_eq!(ctx.put(&uri).token(&admin).bytes(large.clone()).send().await?.ok()?.json()?["has_thumbnail"], json!(true), "after setting one");
    let feed = ctx.feed(&slug, None).await?;
    let link = feed.videos[0].meta.thumbnail.as_ref().context("the post has no thumbnail")?;
    let res = ctx.get(link).send().await?.ok()?;
    check_eq!(res.header("content-type"), Some("image/png"), "the thumbnail's type");
    ensure!(res.body == large, "the thumbnail came back different");
    Ok(())
}

/// Without transcoding, uploads are published as they are, at one resolution.
pub async fn without_transcoding_uploads_publish_as_they_are(ctx: Arc<Ctx>) -> Result<()> {
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let video = fake_mp4();
    let info = ctx.upload_parts(&admin, &slug, &[("meta", &meta("Clip")), ("video", &video)]).await?.ok()?.json()?;
    check_eq!(info["status"], json!("ready"), "the status of a new upload");
    check_eq!(info["size"], json!(video.len()), "the size of a new upload");
    let id = info["id"].as_str().context("no id")?;

    let feed = ctx.feed(&slug, None).await?;
    check_eq!(feed.videos[0].src_set.len(), 1, "the number of sources");
    ensure!(ctx.get(&feed.videos[0].src_set[0].url).send().await?.ok()?.body == video, "the video came back different");
    ctx.get(&format!("/stream/{id}/hls")).send().await?.expect(StatusCode::NOT_FOUND)?;
    Ok(())
}
