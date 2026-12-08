use actix_web::{App, HttpResponse, HttpServer, web};
use slog::{Drain as _, Logger, info, o};
use srv_core::{
    host::{Host, HostConfig, feed_store},
    protocol::{FEED_MIME, FEED_ROUTE, STREAM_ROUTE, THUMBNAIL_ROUTE},
};
use std::io;

mod error;
mod stream;

use error::HttpError;

pub struct AppState {
    pub config: HostConfig,
    pub log: Logger,
}

/// Runs `f` against a freshly opened [`Host`] on actix's blocking pool (rusqlite is sync).
pub async fn with_host<T, F>(state: &web::Data<AppState>, f: F) -> Result<T, HttpError>
where
    T: Send + 'static,
    F: FnOnce(&Host) -> srv_core::Result<T> + Send + 'static,
{
    let config = state.config.clone();
    Ok(web::block(move || f(&Host::open(config)?)).await??)
}

async fn feed(state: web::Data<AppState>, slug: web::Path<String>) -> Result<HttpResponse, HttpError> {
    let xml = with_host(&state, move |host| Ok(feed_store::render(host, &slug)?.to_xml()?)).await?;
    Ok(HttpResponse::Ok().content_type(FEED_MIME).body(xml))
}

fn logger() -> Logger {
    let decorator = slog_term::TermDecorator::new().build();
    let drain = slog_term::FullFormat::new(decorator).build().fuse();
    let drain = slog_async::Async::new(drain).build().fuse();
    Logger::root(drain, o!())
}

#[actix_web::main]
async fn main() -> io::Result<()> {
    let config = HostConfig::load(None).map_err(io::Error::other)?;
    let log = logger();
    let (bind, port) = (config.server.bind.clone(), config.server.port);

    info!(log, "Listening on {bind}:{port}, public URL {}", config.public_url);
    let state = web::Data::new(AppState { config, log });
    HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .route(FEED_ROUTE, web::get().to(feed))
            .route(STREAM_ROUTE, web::get().to(stream::stream))
            .route(THUMBNAIL_ROUTE, web::get().to(stream::thumbnail))
    })
    .bind((bind, port))?
    .run()
    .await
}
