//! Serving video: seeking, conversion and scaling. Links come from feeds and playlists, as they
//! do for clients, so a host is free to lay these out however it likes.
use anyhow::{Context as _, Result, ensure};
use reqwest::StatusCode;
use serde_json::json;
use srv_core::feed::{Feed, VideoSource};
use std::sync::Arc;

use crate::{check_eq, harness::{Ctx, playlist_links}};

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn sources(feed: &Feed) -> Result<&[VideoSource]> {
    Ok(&feed.videos.first().context("the feed has no videos")?.src_set)
}

pub async fn streams_support_seeking(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, _) = ctx.published_video().await?;
    let url = sources(&ctx.feed(&slug, None).await?)?[0].url.clone();
    let whole = ctx.get(&url).send().await?.ok()?;
    let len = whole.body.len();
    ensure!(len > 200, "the video is only {len} bytes");
    check_eq!(whole.header("accept-ranges"), Some("bytes"), "range support");
    check_eq!(whole.header("content-length"), Some(len.to_string().as_str()), "the length");
    ensure!(whole.header("content-type").is_some_and(|t| t.starts_with("video/")), "the type: {:?}", whole.header("content-type"));

    let start = ctx.get(&url).header("range", "bytes=0-99").send().await?.expect(StatusCode::PARTIAL_CONTENT)?;
    check_eq!(start.header("content-range"), Some(format!("bytes 0-99/{len}").as_str()), "the start's range");
    ensure!(start.body == whole.body[..100], "the start came back different");

    let middle = ctx.get(&url).header("range", "bytes=100-").send().await?.expect(StatusCode::PARTIAL_CONTENT)?;
    check_eq!(middle.header("content-range"), Some(format!("bytes 100-{}/{len}", len - 1).as_str()), "an open range");
    ensure!(middle.body == whole.body[100..], "the rest came back different");

    let end = ctx.get(&url).header("range", "bytes=-10").send().await?.expect(StatusCode::PARTIAL_CONTENT)?;
    ensure!(end.body == whole.body[len - 10..], "the end came back different");

    let past = ctx.get(&url).header("range", &format!("bytes={len}-")).send().await?.expect(StatusCode::RANGE_NOT_SATISFIABLE)?;
    if !ctx.host.signed_media {
        check_eq!(past.header("content-range"), Some(format!("bytes */{len}").as_str()), "a range past the end");
    }
    Ok(())
}

pub async fn files_can_be_checked_without_fetching_them(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, _) = ctx.published_video().await?;
    let url = sources(&ctx.feed(&slug, None).await?)?[0].url.clone();
    let whole = ctx.get(&url).send().await?.ok()?;
    let etag = whole.header("etag").context("no ETag")?.to_string();

    let head = ctx.head(&url).send().await?.ok()?;
    ensure!(head.body.is_empty(), "HEAD sent {} bytes", head.body.len());
    check_eq!(head.header("content-length"), whole.header("content-length"), "the length from HEAD");
    check_eq!(head.header("content-type"), whole.header("content-type"), "the type from HEAD");
    check_eq!(head.header("etag"), Some(etag.as_str()), "the ETag from HEAD");

    // Only what's changed has to be sent again.
    ctx.get(&url).header("if-none-match", &etag).send().await?.expect(StatusCode::NOT_MODIFIED)?;
    ctx.get(&url).header("if-none-match", "\"something-else\"").send().await?.ok()?;
    // A range is only for the copy it came from.
    ctx.get(&url).header("range", "bytes=0-9").header("if-range", &etag).send().await?.expect(StatusCode::PARTIAL_CONTENT)?;
    // S3 doesn't do this one, so it can't be asked of a host sending clients to something like it.
    if !ctx.host.signed_media {
        ctx.get(&url).header("range", "bytes=0-9").header("if-range", "\"something-else\"").send().await?.ok()?;
    }
    Ok(())
}

const ALLOW_ORIGIN: &str = "access-control-allow-origin";
const ELSEWHERE: &str = "https://another-site.example";

/// So that a video or feed can be shown on any website.
pub async fn other_sites_can_show_what_viewers_see(ctx: Arc<Ctx>) -> Result<()> {
    let (token, slug, id) = ctx.published_video().await?;
    let feed = ctx.feed(&slug, None).await?;
    let post = &feed.videos[0];
    let mut routes = vec![format!("/feeds/{slug}.xml"), format!("/api/v1/videos/{id}/comments"), format!("/api/v1/videos/{id}/rating"), format!("/api/v1/videos/{id}/views")];
    // A player on another site reads these itself. The rest it only has to show, which is always allowed.
    routes.extend(post.src_set.iter().filter(|s| s.is_dynamic()).map(|s| s.url.clone()));
    if !ctx.host.signed_media {
        routes.push(post.src_set[0].url.clone());
    }
    for route in &routes {
        let res = ctx.get(route).header("origin", ELSEWHERE).send().await?.ok()?;
        check_eq!(res.header(ALLOW_ORIGIN), Some("*"), "who can read {route}");
        check_eq!(res.header("access-control-allow-credentials"), None, "whether {route} takes credentials");
        let asked = ctx.preflight(route, "GET").await?;
        ensure!(asked.status.is_success(), "asking to read {route} gave {}", asked.status);
        check_eq!(asked.header(ALLOW_ORIGIN), Some("*"), "who can ask for {route}");
        let headers = asked.header("access-control-allow-headers").unwrap_or_default().to_lowercase();
        ensure!(headers.contains("range") && !headers.contains("authorization") && !headers.contains('*'), "{route} allows the headers {headers:?}");
    }
    let counted = ctx.post(&format!("/api/v1/videos/{id}/views")).header("origin", ELSEWHERE).send().await?.ok()?;
    check_eq!(counted.header(ALLOW_ORIGIN), Some("*"), "who can count a view");

    // Errors too, or a page can't say what's wrong.
    ctx.set_access(&token, &slug, "private").await?.ok()?;
    let private = ctx.get(&routes[0]).header("origin", ELSEWHERE).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    check_eq!(private.header(ALLOW_ORIGIN), Some("*"), "who can see that a feed's private");
    let missing = ctx.get("/feeds/no-such-feed.xml").header("origin", ELSEWHERE).send().await?.expect(StatusCode::NOT_FOUND)?;
    check_eq!(missing.header(ALLOW_ORIGIN), Some("*"), "who can see that a feed's missing");
    Ok(())
}

pub async fn other_sites_cant_use_anything_else(ctx: Arc<Ctx>) -> Result<()> {
    let (token, slug, id) = ctx.published_video().await?;
    for route in ["/api/v1/server".to_string(), "/api/v1/feeds".into(), format!("/api/v1/feeds/{slug}"), format!("/api/v1/feeds/{slug}/access"), format!("/api/v1/feeds/{slug}/videos")] {
        let res = ctx.get(&route).token(&token).header("origin", ELSEWHERE).send().await?.ok()?;
        check_eq!(res.header(ALLOW_ORIGIN), None, "who can read {route}");
        check_eq!(ctx.preflight(&route, "GET").await?.header(ALLOW_ORIGIN), None, "who can ask for {route}");
    }
    for route in ["/api/v1/auth/challenge".to_string(), "/api/v1/auth/token".into(), format!("/api/v1/feeds/{slug}/uploads")] {
        check_eq!(ctx.preflight(&route, "POST").await?.header(ALLOW_ORIGIN), None, "who can ask to post to {route}");
    }
    // These can be read from anywhere, but not changed.
    for (route, method) in [(format!("/api/v1/videos/{id}/comments"), "POST"), (format!("/api/v1/videos/{id}/rating"), "PUT")] {
        let methods = ctx.preflight(&route, method).await?.header("access-control-allow-methods").unwrap_or_default().to_string();
        ensure!(!methods.contains(method) && !methods.contains('*'), "{route} allows {methods:?}");
    }
    Ok(())
}

pub async fn videos_can_be_saved(ctx: Arc<Ctx>) -> Result<()> {
    let (token, slug, _) = ctx.published_video().await?;
    let url = sources(&ctx.feed(&slug, None).await?)?[0].url.clone();
    let download = format!("{url}{}download=1", if url.contains('?') { '&' } else { '?' });
    let watched = ctx.get(&url).send().await?.ok()?;
    check_eq!(watched.header("content-disposition"), None, "how a video's shown when watching");
    let saved = ctx.get(&download).send().await?.ok()?;
    let disposition = saved.header("content-disposition").unwrap_or_default();
    ensure!(disposition.starts_with("attachment") && disposition.contains("Clip."), "a download came with {disposition:?}");
    ensure!(saved.body == watched.body, "the download isn't the video");
    ctx.get(&download).header("range", "bytes=0-9").send().await?.expect(StatusCode::PARTIAL_CONTENT)?;

    // The same people can save a video as can watch it.
    ctx.set_access(&token, &slug, "teaser").await?.ok()?;
    ctx.get(&download).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    Ok(())
}

pub async fn missing_things_are_not_found(ctx: Arc<Ctx>) -> Result<()> {
    for uri in ["/stream/no-such-video", "/stream/no-such-video/hls", "/thumbnail/no-such-video", "/feeds/no-such-feed.xml", "/feeds/no-such-feed/image"] {
        ctx.get(uri).send().await?.expect(StatusCode::NOT_FOUND)?;
    }
    Ok(())
}

/// The clip is tagged with this, and it shouldn't survive conversion.
pub const CLIP_SECRET: &[u8] = b"secret-location";

/// H.264 and AAC, with its index first so it can play while downloading.
fn check_is_master(bytes: &[u8]) -> Result<()> {
    ensure!(contains(bytes, b"avc1"), "the master isn't H.264");
    ensure!(contains(bytes, b"mp4a"), "the master isn't AAC");
    let position = |atom: &[u8]| bytes.windows(4).position(|w| w == atom);
    let (moov, mdat) = (position(b"moov").context("no index")?, position(b"mdat").context("no media")?);
    ensure!(moov < mdat, "the master isn't set up for streaming");
    ensure!(!contains(bytes, CLIP_SECRET), "the metadata survived");
    Ok(())
}

pub async fn uploads_are_converted_before_being_shown(ctx: Arc<Ctx>) -> Result<()> {
    let token = ctx.admin_token().await?;
    let slug = ctx.new_feed(&token, ctx.admin()).await?;
    let webm = crate::clips::webm()?;
    let id = ctx.upload(&token, &slug, &webm).await?;

    // Viewers can't see it until it's done. Reads the status last: if that's still not ready,
    // then neither was the video when the others were fetched.
    let feed = ctx.feed(&slug, None).await?;
    let stream = ctx.get(&format!("/stream/{id}")).send().await?;
    let hls = ctx.get(&format!("/stream/{id}/hls")).send().await?;
    if ctx.listed(&token, &slug, &id).await?["status"] != json!("ready") {
        ensure!(feed.videos.is_empty(), "an unconverted video is in its feed");
        check_eq!(stream.status, StatusCode::NOT_FOUND, "the stream of an unconverted video");
        check_eq!(hls.status, StatusCode::NOT_FOUND, "the playlist of an unconverted video");
    }

    ctx.until_ready(&token, &slug, &id).await?;
    let listed = ctx.listed(&token, &slug, &id).await?;
    check_eq!(listed["dimensions"], json!([1280, 720]), "the size found");

    let feed = ctx.feed(&slug, None).await?;
    let sources = sources(&feed)?;
    check_eq!((sources[0].mime.as_str(), sources[0].dimensions), ("video/mp4", Some((1280, 720))), "the master source");
    check_is_master(&ctx.get(&sources[0].url).send().await?.ok()?.body)?;
    ensure!(sources[1].is_dynamic(), "the second source isn't scalable: {:?}", sources[1]);
    Ok(())
}

pub async fn compatible_uploads_are_only_rewrapped(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, _) = ctx.published_video().await?;
    let master = ctx.get(&sources(&ctx.feed(&slug, None).await?)?[0].url).send().await?.ok()?.body;
    check_is_master(&master)?;
    // The clip's encoded far larger than a host's own encoding would make it.
    let difference = ctx.host.clip.len().abs_diff(master.len());
    ensure!(difference < 2_000, "{} bytes became {}: it was re-encoded", ctx.host.clip.len(), master.len());
    Ok(())
}

/// A valid header on garbage: only actually reading it shows what it is, which a host can do later.
pub async fn unreadable_uploads_fail_when_converted(ctx: Arc<Ctx>) -> Result<()> {
    let token = ctx.admin_token().await?;
    let slug = ctx.new_feed(&token, ctx.admin()).await?;
    let id = ctx.upload(&token, &slug, &crate::harness::fake_mp4()).await?;

    let start = std::time::Instant::now();
    let video = loop {
        let video = ctx.listed(&token, &slug, &id).await?;
        if video["status"] != json!("pending") && video["status"] != json!("processing") {
            break video;
        }
        ensure!(start.elapsed().as_secs() < 120, "still {} after 2 minutes", video["status"]);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    };
    check_eq!(video["status"], json!("failed"), "the status of something unreadable");
    ensure!(video["status_error"].is_string(), "no reason given: {video}");
    ensure!(ctx.feed(&slug, None).await?.videos.is_empty(), "something unreadable is in its feed");
    ctx.get(&format!("/stream/{id}")).send().await?.expect(StatusCode::NOT_FOUND)?;

    // The owner can clear it up.
    ctx.delete(&format!("/api/v1/videos/{id}")).token(&token).send().await?.expect(StatusCode::NO_CONTENT)?;
    Ok(())
}

pub async fn scaled_versions_play_over_hls(ctx: Arc<Ctx>) -> Result<()> {
    let (_, slug, id) = ctx.published_video().await?;
    let feed = ctx.feed(&slug, None).await?;
    let hls = sources(&feed)?.iter().find(|s| s.is_dynamic()).context("no scalable source")?;
    check_eq!(hls.mime, "application/vnd.apple.mpegurl", "the HLS source's type");

    // Only the resolutions that fit are offered.
    let listing = ctx.get(&hls.url).send().await?.ok()?;
    check_eq!(listing.header("content-type"), Some("application/vnd.apple.mpegurl"), "the playlist's type");
    let listing = listing.text();
    ensure!(listing.starts_with("#EXTM3U"), "not a playlist: {listing}");
    ensure!(listing.contains("RESOLUTION=854x480") && listing.contains("RESOLUTION=1280x720") && !listing.contains("1080"), "{listing}");
    check_eq!(playlist_links(&hls.url, &listing)?.len(), 2, "the variants listed");

    // Asking for more than there is gets the closest there is.
    let at = hls.at_dimensions(1920, 1080);
    let media = ctx.get(&at).send().await?.ok()?.text();
    ensure!(media.contains("#EXT-X-ENDLIST"), "not a finished playlist: {media}");
    check_eq!(media.matches("#EXTINF").count(), 2, "the segments of 8 seconds"); // 6 + 2
    ctx.get(&format!("/stream/{id}/hls?d=huge")).send().await?.expect(StatusCode::BAD_REQUEST)?;

    // Segments work wherever the playlist says, stay the same, and can be seeked in.
    let segment = playlist_links(&at, &media)?.pop().context("no segments")?;
    let first = ctx.get(&segment).send().await?.ok()?;
    check_eq!(first.header("content-type"), Some("video/mp2t"), "a segment's type");
    check_eq!(first.body.first(), Some(&0x47), "the start of a segment"); // MPEG-TS sync byte
    ensure!(ctx.get(&segment).send().await?.ok()?.body == first.body, "a segment changed between requests");
    let part = ctx.get(&segment).header("range", "bytes=0-187").send().await?.expect(StatusCode::PARTIAL_CONTENT)?;
    ensure!(part.body == first.body[..188], "part of a segment came back different");
    Ok(())
}
