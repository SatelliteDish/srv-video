//! The srv server, as a library: every route a host serves, and the background work behind them.
use actix_web::{HttpResponse, dev::ServerHandle, http::header::CACHE_CONTROL, web};
use slog::Logger;
use srv_core::{
    host::{
        Host, HostConfig,
        access::{self, Action},
        feed_store,
    },
    protocol::{FEED_IMAGE_ROUTE, FEED_MIME, FEED_ROUTE, HLS_ROUTE, HLS_SEGMENT_ROUTE, STREAM_ROUTE, THUMBNAIL_ROUTE},
};
use std::{sync::OnceLock, time::Instant};

pub mod api;
mod error;
mod stream;
pub mod worker;

use error::HttpError;

pub struct AppState {
    pub config: HostConfig,
    pub log: Logger,
    pub auth: api::AuthState,
    pub started: Instant,
    /// Set once the server is running; the shutdown endpoint uses it.
    pub server: OnceLock<ServerHandle>,
    pub segments: stream::SegmentEncoder,
}

impl AppState {
    pub fn new(config: HostConfig, log: Logger) -> srv_core::Result<Self> {
        Ok(Self {
            auth: api::AuthState::load_or_create(&config)?,
            segments: stream::SegmentEncoder::new(config.transcode.max_concurrent_segments),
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

/// The feed's XML. Members of a members-only feed get access tokens in their video URLs (see
/// `feed_store::render_for`); a fully private feed is only served to them.
async fn feed(state: web::Data<AppState>, viewer: api::Viewer, slug: web::Path<String>) -> Result<HttpResponse, HttpError> {
    let st = state.clone();
    let (xml, personal) = with_host(&state, move |host| {
        let info = feed_store::require(host, &slug)?;
        let who = viewer.fingerprint(&st.auth, &slug);
        access::require(host, &info, who.as_deref(), Action::See)?;
        let token = match who {
            Some(fp) if info.access.members_only() && access::is_allowed(host, &info, Some(&fp))? => {
                Some(st.auth.issue_access(&fp, &slug)?)
            }
            _ => None,
        };
        let xml = feed_store::render_for(host, &slug, token.as_deref())?.to_xml()?;
        Ok((xml, token.is_some() || info.access == srv_core::feed::Access::Private))
    })
    .await?;
    let mut response = HttpResponse::Ok();
    if personal {
        // Holds someone's access tokens, or members-only content: never cache it in between.
        response.insert_header((CACHE_CONTROL, "private, no-store"));
    }
    Ok(response.content_type(FEED_MIME).body(xml))
}

/// Every route: the public ones viewers use, plus the management API.
pub fn routes(cfg: &mut web::ServiceConfig) {
    // Files answer HEAD too, so players can ask a video's size and type without fetching it.
    cfg.route(FEED_ROUTE, web::get().to(feed))
        .service(web::resource(STREAM_ROUTE).route(web::get().to(stream::stream)).route(web::head().to(stream::stream)))
        .route(HLS_ROUTE, web::get().to(stream::hls_playlist))
        .service(web::resource(HLS_SEGMENT_ROUTE).route(web::get().to(stream::hls_segment)).route(web::head().to(stream::hls_segment)))
        .service(web::resource(THUMBNAIL_ROUTE).route(web::get().to(stream::thumbnail)).route(web::head().to(stream::thumbnail)))
        .service(web::resource(FEED_IMAGE_ROUTE).route(web::get().to(stream::feed_image)).route(web::head().to(stream::feed_image)))
        .configure(api::routes);
}

