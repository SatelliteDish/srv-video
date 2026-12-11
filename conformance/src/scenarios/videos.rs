//! Uploading and managing videos.
use anyhow::{Context as _, Result, ensure};
use reqwest::StatusCode;
use serde_json::json;
use srv_core::protocol::MAX_IMAGE_BYTES;
use std::sync::Arc;

use crate::{check_eq, harness::{Ctx, PNG, account, fake_mp4, meta}};

pub async fn upload_list_edit_delete(ctx: Arc<Ctx>) -> Result<()> {
    let bob = ctx.login(&account("Bob").await?).await?;
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let meta = serde_json::to_vec(&json!({
        "title": "Kitten", "thumbnail": null, "description": "so small", "tags": ["cat"], "references": {}, "related": [],
    }))?;
    let info = ctx.upload_with_meta(&admin, &slug, &meta, &ctx.host.clip).await?;
    let id = info["id"].as_str().context("no id")?.to_string();
    let thumbnail = ctx.put(&format!("/api/v1/videos/{id}/thumbnail")).token(&admin).bytes(PNG.to_vec()).send().await?.ok()?.json()?;
    check_eq!(thumbnail["has_thumbnail"], json!(true), "after setting a thumbnail");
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

    // The biggest that's allowed has to fit, however a host gets its requests.
    let biggest = [PNG, &vec![0; MAX_IMAGE_BYTES - PNG.len()]].concat();
    check_eq!(ctx.put(&uri).token(&admin).bytes(biggest).send().await?.ok()?.json()?["has_thumbnail"], json!(true), "after the biggest image allowed");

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

/// Bytes long enough to take three parts, that hosts accept without looking closer.
fn three_parts(part_size: u64) -> Vec<u8> {
    let mut video = fake_mp4();
    video.resize(part_size as usize * 2 + 1000, 9);
    for (i, byte) in video.iter_mut().enumerate().skip(32) {
        *byte = (i % 251) as u8; // so a part in the wrong place shows
    }
    video
}

pub async fn interrupted_uploads_carry_on(ctx: Arc<Ctx>) -> Result<()> {
    let token = ctx.admin_token().await?;
    let slug = ctx.new_feed(&token, ctx.admin()).await?;
    // Sized from a first session, as it's the host that decides how to divide a file.
    let probe = ctx.start_upload(&token, &slug, 1).await?;
    let part_size = probe["part_size"].as_u64().context("no part size")?;
    ctx.delete(&format!("/api/v1/uploads/{}", probe["id"].as_str().context("no id")?)).token(&token).send().await?.expect(StatusCode::NO_CONTENT)?;

    let video = three_parts(part_size);
    let session = ctx.start_upload(&token, &slug, video.len()).await?;
    let id = session["id"].as_str().context("no id")?;
    check_eq!(session["part_count"], json!(3), "the number of parts");
    check_eq!(session["size"], json!(video.len()), "the size");
    let uri = format!("/api/v1/uploads/{id}");

    // In any order, and then the connection's lost before the rest are sent.
    let last = ctx.send_part(&token, &session, &video, 3).await?;
    let first = ctx.send_part(&token, &session, &video, 1).await?;
    let progress = ctx.get(&uri).token(&token).send().await?.ok()?.json()?;
    check_eq!(progress["parts"], json!([{ "number": 1, "etag": first }, { "number": 3, "etag": last }]), "what arrived");

    // Nothing shows until it's finished.
    ensure!(ctx.feed(&slug, None).await?.videos.is_empty(), "an unfinished upload is in its feed");
    let complete = format!("{uri}/complete");
    let parts = |list: serde_json::Value| json!({ "parts": list });
    let partial = parts(json!([{ "number": 1, "etag": first }, { "number": 3, "etag": last }]));
    ctx.post(&complete).token(&token).json(&partial).send().await?.expect(StatusCode::BAD_REQUEST)?;

    // Carrying on: a part that was sent again replaces what arrived before.
    let middle = ctx.send_part(&token, &session, &video, 2).await?;
    let first = ctx.send_part(&token, &session, &video, 1).await?;
    let wrong = parts(json!([{ "number": 1, "etag": "\"not-this\"" }, { "number": 2, "etag": middle }, { "number": 3, "etag": last }]));
    ctx.post(&complete).token(&token).json(&wrong).send().await?.expect(StatusCode::BAD_REQUEST)?;

    let all = parts(json!([{ "number": 1, "etag": first }, { "number": 2, "etag": middle }, { "number": 3, "etag": last }]));
    let info = ctx.post(&complete).token(&token).json(&all).send().await?.ok()?.json()?;
    check_eq!(info["id"], json!(id), "the video's id");
    check_eq!(info["size"], json!(video.len()), "the video's size");
    // Finishing again is fine, as the answer can get lost on the way back.
    check_eq!(ctx.post(&complete).token(&token).json(&all).send().await?.ok()?.json()?["id"], json!(id), "finishing twice");
    ctx.listed(&token, &slug, id).await?;

    if !ctx.host.transcoding {
        let stream = &ctx.feed(&slug, None).await?.videos[0].src_set[0].url;
        ensure!(ctx.get(stream).send().await?.ok()?.body == video, "the video came back different");
    }
    Ok(())
}

pub async fn uploads_in_parts_are_for_the_feeds_owner(ctx: Arc<Ctx>) -> Result<()> {
    let bob = ctx.login(&account("Bob").await?).await?;
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let start = |token: String, slug: String| {
        let body = json!({ "meta": serde_json::from_slice::<serde_json::Value>(&meta("Parts")).unwrap(), "size": 10 });
        ctx.post(&format!("/api/v1/feeds/{slug}/uploads")).token(&token).json(&body).send()
    };
    start(bob.clone(), slug.clone()).await?.expect(StatusCode::FORBIDDEN)?;
    start(admin.clone(), "no-such-feed".into()).await?.expect(StatusCode::NOT_FOUND)?;

    let session = ctx.start_upload(&admin, &slug, 10).await?;
    let id = session["id"].as_str().context("no id")?;
    let uri = format!("/api/v1/uploads/{id}");
    let numbers = json!({ "numbers": [1] });
    let finish = json!({ "parts": [] });
    ctx.get(&uri).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    ctx.get(&uri).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.post(&format!("{uri}/parts")).token(&bob).json(&numbers).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.post(&format!("{uri}/complete")).token(&bob).json(&finish).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.delete(&uri).token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;

    // The part URL is what lets someone send a part, and it can be guessed from nothing else.
    let url = ctx.part_url(&admin, &session, 1).await?;
    let (path, _) = url.split_once('?').context("no key in the part URL")?;
    let res = ctx.put(path).bytes(vec![1; 10]).send().await?;
    ensure!(res.status.is_client_error(), "a part with no key got {}", res.status);
    let res = ctx.put(&format!("{path}?key=wrong")).bytes(vec![1; 10]).send().await?;
    ensure!(res.status.is_client_error(), "a part with the wrong key got {}", res.status);
    check_eq!(ctx.get(&uri).token(&admin).send().await?.ok()?.json()?["parts"], json!([]), "what arrived");

    ctx.delete(&uri).token(&admin).send().await?.expect(StatusCode::NO_CONTENT)?;
    ctx.get(&uri).token(&admin).send().await?.expect(StatusCode::NOT_FOUND)?;
    Ok(())
}

pub async fn bad_uploads_in_parts_are_refused(ctx: Arc<Ctx>) -> Result<()> {
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let good = serde_json::from_slice::<serde_json::Value>(&meta("Parts"))?;
    let uri = format!("/api/v1/feeds/{slug}/uploads");

    // Empty, far too big, or with no title.
    ctx.post(&uri).token(&admin).json(&json!({ "meta": good, "size": 0 })).send().await?.expect(StatusCode::BAD_REQUEST)?;
    ctx.post(&uri).token(&admin).json(&json!({ "meta": good, "size": u64::MAX / 2 })).send().await?.expect(StatusCode::BAD_REQUEST)?;
    let mut untitled = good.clone();
    untitled["title"] = "".into();
    ctx.post(&uri).token(&admin).json(&json!({ "meta": untitled, "size": 10 })).send().await?.expect(StatusCode::BAD_REQUEST)?;

    let session = ctx.start_upload(&admin, &slug, 500).await?;
    let id = session["id"].as_str().context("no id")?;
    let parts = format!("/api/v1/uploads/{id}/parts");
    // Parts it doesn't have.
    for number in [0, 2] {
        ctx.post(&parts).token(&admin).json(&json!({ "numbers": [number] })).send().await?.expect(StatusCode::BAD_REQUEST)?;
    }
    // The wrong size: a part is exactly what the session says, so a file can't change partway. A
    // host may only be able to tell when it's finished, if parts go somewhere else.
    let complete = format!("/api/v1/uploads/{id}/complete");
    for size in [499, 501] {
        let url = ctx.part_url(&admin, &session, 1).await?;
        if let Ok(res) = ctx.put(&url).bytes(vec![1; size]).send().await
            && let Some(etag) = res.status.is_success().then(|| res.header("etag").map(str::to_string)).flatten()
        {
            let finish = json!({ "parts": [{ "number": 1, "etag": etag }] });
            ctx.post(&complete).token(&admin).json(&finish).send().await?.expect(StatusCode::BAD_REQUEST)?;
        }
    }

    // Not a video, however it's sent. A host doesn't lose the upload over it, so it can be fixed.
    let etag = ctx.send_part(&admin, &session, &[b'x'; 500], 1).await?;
    let finish = json!({ "parts": [{ "number": 1, "etag": etag }] });
    ctx.post(&format!("/api/v1/uploads/{id}/complete")).token(&admin).json(&finish).send().await?.expect(StatusCode::BAD_REQUEST)?;
    check_eq!(ctx.get(&format!("/api/v1/feeds/{slug}/videos")).token(&admin).send().await?.ok()?.json()?["videos"], json!([]), "the videos");
    ctx.delete(&format!("/api/v1/uploads/{id}")).token(&admin).send().await?.expect(StatusCode::NO_CONTENT)?;
    Ok(())
}

/// srv's own client, as the desktop app and tools use it.
pub async fn the_client_uploads_and_resumes(ctx: Arc<Ctx>) -> Result<()> {
    use srv_core::api::ApiClient;
    use std::sync::{Arc as StdArc, Mutex};
    let token = ctx.admin_token().await?;
    let slug = ctx.new_feed(&token, ctx.admin()).await?;
    let client = ApiClient::new(ctx.host.base.as_str(), ctx.admin().clone())?;
    let probe = ctx.start_upload(&token, &slug, 1).await?;
    let part_size = probe["part_size"].as_u64().context("no part size")?;
    client.abort_upload(probe["id"].as_str().context("no id")?).await?;

    let video = three_parts(part_size);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("video.mp4");
    std::fs::write(&path, &video)?;
    let thumbnail = dir.path().join("thumbnail.png");
    std::fs::write(&thumbnail, PNG)?;
    let meta: srv_core::feed::VideoMetadata = serde_json::from_slice(&meta("Clip"))?;

    let seen = StdArc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let info = client.upload(&slug, &path, &meta, Some(&thumbnail), move |done, total| log.lock().unwrap().push((done, total))).await?;
    check_eq!(info.size, video.len() as u64, "the size uploaded");
    check_eq!(info.has_thumbnail, true, "the thumbnail sent with it");
    let seen = seen.lock().unwrap().clone();
    check_eq!(seen.last(), Some(&(video.len() as u64, video.len() as u64)), "the last progress reported");
    ensure!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "progress went backwards");
    ensure!(seen.len() > 10, "only {} progress reports", seen.len());

    // Carrying on: only what's missing goes, and the wrong file is refused.
    let session = client.start_upload(&slug, &meta, video.len() as u64).await?;
    let raw = serde_json::to_value(&session)?;
    ctx.send_part(&token, &raw, &video, 2).await?;
    let short = dir.path().join("short.mp4");
    std::fs::write(&short, &video[..100])?;
    ensure!(client.resume_upload(&session.id, &short, |_, _| {}).await.is_err(), "resumed with the wrong file");

    let first = StdArc::new(Mutex::new(None));
    let log = first.clone();
    let resumed = client.resume_upload(&session.id, &path, move |done, _| { log.lock().unwrap().get_or_insert(done); }).await?;
    check_eq!(*first.lock().unwrap(), Some(part_size), "where it carried on from");
    check_eq!(resumed.id, session.id, "the video's id");

    if !ctx.host.transcoding {
        let feed = ctx.feed(&slug, None).await?;
        for post in &feed.videos {
            ensure!(ctx.get(&post.src_set[0].url).send().await?.ok()?.body == video, "a video came back different");
        }
    }
    Ok(())
}

/// A video too big to hold in memory, uploaded by srv's own client and read back in chunks.
pub async fn large_videos_go_both_ways(ctx: Arc<Ctx>) -> Result<()> {
    use futures_util::StreamExt as _;
    use std::io::Write as _;
    use srv_core::api::ApiClient;
    let size = ctx.host.large_upload_mib.context("no size given")? * 1024 * 1024;
    let token = ctx.admin_token().await?;
    let slug = ctx.new_feed(&token, ctx.admin()).await?;

    // Every byte depends on where it is, so anything out of place shows.
    let byte_at = |at: u64| (at % 251) as u8 ^ ((at >> 20) % 251) as u8;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("large.mp4");
    let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
    let head = fake_mp4();
    for at in 0..size {
        file.write_all(&[head.get(at as usize).filter(|_| at < 32).copied().unwrap_or_else(|| byte_at(at))])?;
    }
    file.into_inner()?.sync_all()?;

    let client = ApiClient::new(ctx.host.base.as_str(), ctx.admin().clone())?;
    let meta: srv_core::feed::VideoMetadata = serde_json::from_slice(&meta("Large"))?;
    let info = client.upload(&slug, &path, &meta, None, |_, _| {}).await?;
    check_eq!(info.size, size, "the size uploaded");

    let url = ctx.feed(&slug, None).await?.videos[0].src_set[0].url.clone();
    let mut stream = ctx.host.http.get(&url).send().await?.error_for_status()?.bytes_stream();
    let mut at = 0u64;
    while let Some(chunk) = stream.next().await {
        for &byte in chunk?.iter() {
            if at >= 32 {
                ensure!(byte == byte_at(at), "byte {at} came back different");
            }
            at += 1;
        }
    }
    check_eq!(at, size, "the size downloaded");
    Ok(())
}

pub async fn long_lists_come_in_pages(ctx: Arc<Ctx>) -> Result<()> {
    let token = ctx.admin_token().await?;
    let slug = ctx.new_feed(&token, ctx.admin()).await?;
    let uri = format!("/api/v1/feeds/{slug}/videos");
    let mut ids = Vec::new();
    for _ in 0..5 {
        ids.push(ctx.upload(&token, &slug, &ctx.host.clip).await?);
    }

    let (mut seen, mut after) = (Vec::new(), None::<String>);
    loop {
        let target = match &after {
            Some(after) => format!("{uri}?limit=2&after={after}"),
            None => format!("{uri}?limit=2"),
        };
        let page = ctx.get(&target).token(&token).send().await?.ok()?.json()?;
        let videos = page["videos"].as_array().context("no videos")?;
        ensure!(videos.len() <= 2, "asked for 2, got {}", videos.len());
        seen.extend(videos.iter().map(|v| v["id"].as_str().unwrap_or_default().to_string()));
        match page["next"].as_str() {
            Some(next) => after = Some(next.to_string()),
            None => break,
        }
        ensure!(seen.len() <= ids.len(), "more pages than videos");
    }
    let mut expected = ids.clone();
    seen.sort();
    expected.sort();
    check_eq!(seen, expected, "the videos across all pages");

    ctx.get(&format!("{uri}?after=nonsense")).token(&token).send().await?.expect(StatusCode::BAD_REQUEST)?;
    Ok(())
}

/// Without transcoding, uploads are published as they are, at one resolution.
pub async fn without_transcoding_uploads_publish_as_they_are(ctx: Arc<Ctx>) -> Result<()> {
    let admin = ctx.admin_token().await?;
    let slug = ctx.new_feed(&admin, ctx.admin()).await?;
    let video = fake_mp4();
    let info = ctx.upload_with_meta(&admin, &slug, &meta("Clip"), &video).await?;
    check_eq!(info["status"], json!("ready"), "the status of a new upload");
    check_eq!(info["size"], json!(video.len()), "the size of a new upload");
    let id = info["id"].as_str().context("no id")?;

    let feed = ctx.feed(&slug, None).await?;
    check_eq!(feed.videos[0].src_set.len(), 1, "the number of sources");
    ensure!(ctx.get(&feed.videos[0].src_set[0].url).send().await?.ok()?.body == video, "the video came back different");
    ctx.get(&format!("/stream/{id}/hls")).send().await?.expect(StatusCode::NOT_FOUND)?;
    Ok(())
}
