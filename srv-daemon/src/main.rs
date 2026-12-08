use actix_web::{App, HttpResponse, HttpServer, dev::ServerHandle, web};
use slog::{Drain as _, Logger, info, o, warn};
use srv_core::{
    host::{Host, HostConfig, daemon::ControlFile, feed_store},
    protocol::{FEED_IMAGE_ROUTE, FEED_MIME, FEED_ROUTE, STREAM_ROUTE, THUMBNAIL_ROUTE},
    unix_now,
};
use std::{io, sync::OnceLock, time::Instant};

mod api;
mod error;
mod stream;

use error::HttpError;

pub struct AppState {
    pub config: HostConfig,
    pub log: Logger,
    pub auth: api::AuthState,
    pub started: Instant,
    /// Set once the server is running; the shutdown endpoint uses it.
    pub server: OnceLock<ServerHandle>,
}

impl AppState {
    pub fn new(config: HostConfig, log: Logger) -> srv_core::Result<Self> {
        Ok(Self {
            auth: api::AuthState::load_or_create(&config)?,
            config,
            log,
            started: Instant::now(),
            server: OnceLock::new(),
        })
    }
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

/// Every route: the public ones viewers use, plus the management API.
pub fn routes(cfg: &mut web::ServiceConfig) {
    cfg.route(FEED_ROUTE, web::get().to(feed))
        .route(STREAM_ROUTE, web::get().to(stream::stream))
        .route(THUMBNAIL_ROUTE, web::get().to(stream::thumbnail))
        .route(FEED_IMAGE_ROUTE, web::get().to(stream::feed_image))
        .configure(api::routes);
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
    let state = web::Data::new(AppState::new(config.clone(), log.clone()).map_err(io::Error::other)?);

    let server = HttpServer::new({
        let state = state.clone();
        move || App::new().app_data(state.clone()).configure(routes)
    })
    .bind((bind.as_str(), port))?
    .run();
    let _ = state.server.set(server.handle());

    let control = ControlFile {
        pid: std::process::id(),
        version: api::server::VERSION.into(),
        started_at: unix_now(),
        bind: bind.clone(),
        port,
    };
    if let Err(e) = control.write(&config) {
        warn!(log, "Could not write control file, local clients won't see this server: {e}");
    }
    info!(log, "Listening on {bind}:{port}, public URL {}", config.public_url);
    if config.admins.is_empty() {
        warn!(log, "No admins configured: run `srv-host admin add` to manage this host");
    }

    let result = server.await;
    let _ = ControlFile::remove(&config);
    info!(log, "Stopped");
    result
}
