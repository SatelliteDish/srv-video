//! A site that sells access to its videos, built on Axum. Anyone can look through the feed, and
//! people who join can watch it, in any srv app and under their own account.
//!
//! ```bash
//! cargo build -p srv-host && examples/seed.sh teaser    # something to watch
//! cargo run -p srv-server --example axum_mounted        # http://127.0.0.1:3000
//! ```
//!
//! It shows:
//! - srv's routes beside the site's own, under `/video`
//! - reading and changing the host's data from the site's code, with [`Engine::with_host`]
//! - finishing what's in progress when asked to stop
//!
//! The settings are `SRV_PUBLIC_URL`, `SRV_DATA_DIR`, `SRV_SERVER__PORT`, `SRV_ADMINS`,
//! `SRV_TRANSCODE__ENABLED` and `INVITE_CODE`, and all have defaults. It's also what
//! `srv-conformance --daemon-bin` tests in CI, which sets them itself.
use axum::{
    Form, Router,
    extract::State,
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use srv_core::{
    host::{
        HostConfig,
        access::{self, AccessEntry, ListKind},
        feed_store,
        video::{self, VideoStatus},
    },
    protocol,
};
use srv_server::Engine;
use std::{env, error::Error};

/// The feed this site is about, which `examples/seed.sh` creates.
const FEED: &str = "patterns";

#[derive(Clone)]
struct Site {
    engine: Engine,
    /// Stands in for however you'd take payment. With a payment provider, `let_in` would be called
    /// from its webhook instead, with the fingerprint the buyer gave at checkout.
    invite_code: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let setting = |name: &str, default: &str| env::var(name).unwrap_or_else(|_| default.to_string());
    let port: u16 = setting("SRV_SERVER__PORT", "3000").parse()?;

    // Where viewers reach the host. Its path has to be the one it's mounted under below.
    let mut config = HostConfig::new(setting("SRV_PUBLIC_URL", &format!("http://127.0.0.1:{port}/video")), setting("SRV_DATA_DIR", "srv-data"));
    // Fingerprints of accounts that can manage the host from the srv apps. `srv-host account` shows yours.
    config.admins = serde_json::from_str(&setting("SRV_ADMINS", "[]"))?;
    config.transcode.enabled = setting("SRV_TRANSCODE__ENABLED", "true") == "true";

    let engine = Engine::new(config)?;
    let worker = engine.spawn_worker();
    let site = Site { engine: engine.clone(), invite_code: setting("INVITE_CODE", "open-sesame") };
    let app = Router::new()
        .route("/", get(home))
        .route("/join", post(join))
        .with_state(site)
        .nest("/video", engine.router());

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("Listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app).with_graceful_shutdown(asked_to_stop()).await?;
    worker.abort();
    Ok(())
}

async fn home(State(site): State<Site>) -> Response {
    let base = site.engine.config().public_url.clone();
    let found = site.engine.with_host(|host| Ok((feed_store::get(host, FEED)?, video::list(host, FEED)?))).await;
    let (feed, videos) = match found {
        Ok((Some(feed), videos)) => (feed, videos),
        Ok((None, _)) => return page(StatusCode::OK, "Nothing here yet", "<p>Run <code>examples/seed.sh teaser</code> to add some videos, then reload.</p>"),
        Err(e) => return failed(&e),
    };
    // A fully private feed's titles are private too, so they don't belong on a public page.
    if feed.access == access::Access::Private {
        return page(StatusCode::OK, "Members only", &join_form(""));
    }
    let mut cards = String::new();
    for video in videos.iter().filter(|v| v.status == VideoStatus::Ready) {
        let picture = if video.has_thumbnail { format!(r#"<img src="{}" alt="">"#, escape(&protocol::thumbnail_url(&base, &video.id))) } else { String::new() };
        cards += &format!("<li>{picture}<strong>{}</strong></li>", escape(&video.meta.title));
    }
    let body = format!(
        "<p>{}</p><ul>{cards}</ul>{}<p>Already joined? Open this in a srv app to watch:<br><code>{}</code></p>",
        escape(&feed.fields.description),
        join_form(""),
        escape(&protocol::feed_url(&base, FEED)),
    );
    page(StatusCode::OK, &feed.fields.title, &body)
}

#[derive(Deserialize)]
struct Join {
    fingerprint: String,
    code: String,
}

async fn join(State(site): State<Site>, Form(Join { fingerprint, code }): Form<Join>) -> Response {
    if code.trim() != site.invite_code {
        return page(StatusCode::FORBIDDEN, "That code isn't right", &join_form(&fingerprint));
    }
    match let_in(&site.engine, fingerprint.clone(), "joined on the website").await {
        Ok(()) => {
            let feed = protocol::feed_url(&site.engine.config().public_url, FEED);
            page(StatusCode::OK, "You're in", &format!("<p>Open this in a srv app, signed in with that account:<br><code>{}</code></p>", escape(&feed)))
        }
        // What's wrong with the fingerprint, in words meant for whoever typed it.
        Err(srv_core::Error::Invalid(why)) => page(StatusCode::BAD_REQUEST, "That didn't work", &format!("<p>{}</p>{}", escape(&why), join_form(&fingerprint))),
        Err(e) => failed(&e),
    }
}

/// Lets an account watch. It works straight away, and `access::remove` undoes it just as quickly.
async fn let_in(engine: &Engine, fingerprint: String, note: &str) -> srv_core::Result<()> {
    let entry = AccessEntry { fingerprint, note: note.to_string() };
    engine.with_host(move |host| access::add(host, FEED, ListKind::Allow, entry)).await
}

fn join_form(fingerprint: &str) -> String {
    format!(
        r#"<form method="post" action="/join"><h2>Join</h2>
        <label>Your srv account's fingerprint, from the app's account page
          <input name="fingerprint" value="{}" required minlength="64" maxlength="64" autocomplete="off" spellcheck="false"></label>
        <label>Invite code <input name="code" required autocomplete="off"></label>
        <button>Join</button></form>"#,
        escape(fingerprint),
    )
}

fn failed(e: &srv_core::Error) -> Response {
    // The details are for you, not for visitors.
    eprintln!("Something went wrong: {e}");
    page(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong", "<p>Please try again later.</p>")
}

/// `body` is HTML, and `title` is text.
fn page(status: StatusCode, title: &str, body: &str) -> Response {
    let title = escape(title);
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
        <title>{title}</title><style>{STYLE}</style><main><h1><a href="/">{title}</a></h1>{body}</main></html>"#
    );
    (status, Html(html)).into_response()
}

/// Titles and descriptions are whatever someone typed, so they can't go into a page as they are.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

const STYLE: &str = "
    :root { color-scheme: light dark }
    body { font: 1rem/1.5 system-ui, sans-serif; margin: 0 }
    main { max-width: 60rem; margin: 0 auto; padding: 2rem 1rem }
    h1 a { color: inherit; text-decoration: none }
    ul { list-style: none; padding: 0; display: grid; gap: 1.5rem; grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr)) }
    img { width: 100%; aspect-ratio: 16 / 9; object-fit: cover; border-radius: .5rem; display: block; margin-bottom: .5rem }
    form { border: 1px solid #8886; border-radius: .5rem; padding: 0 1rem 1rem; margin: 2rem 0; display: grid; gap: .75rem }
    input { display: block; width: 100%; box-sizing: border-box; font: inherit; padding: .4rem }
    button { font: inherit; padding: .5rem 1rem; justify-self: start }
    code { overflow-wrap: anywhere }
";

/// Waits for Ctrl-C, or for a service manager or container to ask.
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signals can be listened for");
        tokio::select! { _ = tokio::signal::ctrl_c() => (), _ = terminate.recv() => () }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
