//! A site with its own pages for watching videos, built on Actix Web. The pages are plain HTML from
//! the server, with no JavaScript: a browser's own player handles the rest.
//!
//! ```bash
//! cargo build -p srv-host && examples/seed.sh           # something to watch
//! cargo run -p srv-actix --example actix_mounted        # http://127.0.0.1:3000
//! ```
//!
//! It shows:
//! - srv's routes beside the site's own, under `/video`
//! - listing a feed's videos from the site's code, with [`Engine::with_host`]
//! - a page for each video, with what other sites need to show a preview of it
//! - respecting who can see a feed
//!
//! The settings are `SRV_PUBLIC_URL`, `SRV_DATA_DIR`, `SRV_SERVER__PORT`, `SRV_ADMINS` and
//! `SRV_TRANSCODE__ENABLED`, and all have defaults. It's also what `srv-conformance --daemon-bin`
//! tests in CI, which sets them itself.
use actix_web::{App, HttpResponse, HttpServer, http::StatusCode, middleware::NormalizePath, web};
use srv_core::{
    feed::Access,
    host::{
        HostConfig,
        feed_store::{self, FeedInfo},
        video::{self, VideoInfo, VideoStatus},
    },
    protocol,
};
use srv_server::Engine;
use std::{env, error::Error};

/// The feed this site is about, which `examples/seed.sh` creates.
const FEED: &str = "patterns";

#[actix_web::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let setting = |name: &str, default: &str| env::var(name).unwrap_or_else(|_| default.to_string());
    let port: u16 = setting("SRV_SERVER__PORT", "3000").parse()?;

    // Where viewers reach the host. Its path has to be the one it's mounted under below.
    let mut config = HostConfig::new(setting("SRV_PUBLIC_URL", &format!("http://127.0.0.1:{port}/video")), setting("SRV_DATA_DIR", "srv-data"));
    // Fingerprints of accounts that can manage the host from the srv apps. `srv-host account` shows yours.
    config.admins = serde_json::from_str(&setting("SRV_ADMINS", "[]"))?;
    config.transcode.enabled = setting("SRV_TRANSCODE__ENABLED", "true") == "true";

    // One engine for the whole program, which every worker thread shares.
    let engine = Engine::new(config)?;
    let worker = engine.spawn_worker();
    println!("Listening on http://127.0.0.1:{port}");
    HttpServer::new(move || {
        App::new()
            .app_data(web::Data::new(engine.clone()))
            .service(srv_actix::scope("/video", &engine))
            .service(
                web::scope("")
                    // Only for the site's own pages, as srv's paths have to arrive untouched.
                    .wrap(NormalizePath::trim())
                    .route("/", web::get().to(home))
                    .route("/watch/{id}", web::get().to(watch))
                    .default_service(web::to(|| async { not_found() })),
            )
    })
    .bind(("127.0.0.1", port))?
    // Actix stops by itself on Ctrl-C or SIGTERM, once what's in progress is done or this is up.
    .shutdown_timeout(10)
    .run()
    .await?;
    worker.abort();
    Ok(())
}

/// The feed and what's published in it, if it's there and anyone can see it.
async fn published(engine: &Engine) -> srv_core::Result<Option<(FeedInfo, Vec<VideoInfo>)>> {
    engine
        .with_host(|host| {
            let Some(feed) = feed_store::get(host, FEED)?.filter(|feed| feed.access == Access::Public) else { return Ok(None) };
            // The list is for the feed's owner too, so it has videos that aren't converted yet.
            let videos = video::list(host, FEED)?.into_iter().filter(|v| v.status == VideoStatus::Ready).collect();
            Ok(Some((feed, videos)))
        })
        .await
}

async fn home(engine: web::Data<Engine>) -> HttpResponse {
    let (feed, videos) = match published(&engine).await {
        Ok(Some(found)) => found,
        Ok(None) => return page(StatusCode::OK, "Nothing here yet", "", "<p>Run <code>examples/seed.sh</code> to add some videos, then reload.</p>"),
        Err(e) => return failed(&e),
    };
    let base = &engine.config().public_url;
    let body = format!(
        "<h1>{}</h1><p>{}</p>{}<p>Follow along in a srv app or any RSS reader: <a href=\"{url}\">{url}</a></p>",
        escape(&feed.fields.title),
        escape(&feed.fields.description),
        cards(base, videos.iter()),
        url = escape(&protocol::feed_url(base, FEED)),
    );
    page(StatusCode::OK, &feed.fields.title, "", &body)
}

async fn watch(engine: web::Data<Engine>, id: web::Path<String>) -> HttpResponse {
    let videos = match published(&engine).await {
        Ok(Some((_, videos))) => videos,
        Ok(None) => return not_found(),
        Err(e) => return failed(&e),
    };
    // Looking in the feed, rather than for the id alone, keeps other feeds' videos off this site.
    let Some(video) = videos.iter().find(|v| v.id == *id) else { return not_found() };

    let base = &engine.config().public_url;
    let (title, stream) = (escape(&video.meta.title), escape(&protocol::stream_url(base, &video.id)));
    let description = escape(video.meta.description.as_deref().unwrap_or_default());
    let poster = if video.has_thumbnail { escape(&protocol::thumbnail_url(base, &video.id)) } else { String::new() };
    let head = format!(
        r#"<meta name="description" content="{description}"><meta property="og:type" content="video.other">
        <meta property="og:title" content="{title}"><meta property="og:image" content="{poster}"><meta property="og:video" content="{stream}">"#
    );
    let body = format!(
        r#"<video controls playsinline preload="metadata" poster="{poster}" src="{stream}"></video>
        <h1>{title}</h1><p class="text">{description}</p><p><a href="{stream}?download=1">Download</a></p>
        <h2>More</h2>{}"#,
        cards(base, videos.iter().filter(|v| v.id != video.id).take(4)),
    );
    page(StatusCode::OK, &video.meta.title, &head, &body)
}

fn cards<'a>(base: &str, videos: impl Iterator<Item = &'a VideoInfo>) -> String {
    let cards: String = videos
        .map(|video| {
            let picture = if video.has_thumbnail { format!(r#"<img src="{}" alt="" loading="lazy">"#, escape(&protocol::thumbnail_url(base, &video.id))) } else { String::new() };
            format!(r#"<li><a href="/watch/{}">{picture}{}</a></li>"#, escape(&video.id), escape(&video.meta.title))
        })
        .collect();
    format!("<ul>{cards}</ul>")
}

fn not_found() -> HttpResponse {
    page(StatusCode::NOT_FOUND, "Not found", "", "<h1>Not found</h1><p>There's nothing at this address.</p>")
}

fn failed(e: &srv_core::Error) -> HttpResponse {
    // The details are for you, not for visitors.
    eprintln!("Something went wrong: {e}");
    page(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong", "", "<h1>Something went wrong</h1><p>Please try again later.</p>")
}

/// `head` and `body` are HTML, and `title` is text.
fn page(status: StatusCode, title: &str, head: &str, body: &str) -> HttpResponse {
    let title = escape(title);
    HttpResponse::build(status).content_type("text/html; charset=utf-8").body(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
        <title>{title}</title>{head}<style>{STYLE}</style></head><body><nav><a href="/">All videos</a></nav><main>{body}</main></body></html>"#
    ))
}

/// Titles and descriptions are whatever someone typed, so they can't go into a page as they are.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

const STYLE: &str = "
    :root { color-scheme: light dark }
    body { font: 1rem/1.5 system-ui, sans-serif; margin: 0 auto; max-width: 60rem; padding: 1rem }
    a { color: inherit }
    video { width: 100%; aspect-ratio: 16 / 9; background: #000; border-radius: .5rem }
    ul { list-style: none; padding: 0; display: grid; gap: 1.5rem; grid-template-columns: repeat(auto-fill, minmax(13rem, 1fr)) }
    li a { text-decoration: none; font-weight: 600 }
    img { width: 100%; aspect-ratio: 16 / 9; object-fit: cover; border-radius: .5rem; display: block; margin-bottom: .5rem }
    .text { white-space: pre-line }
";
