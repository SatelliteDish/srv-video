//! Health, status and shutdown. Types in `srv_core::api::server`.
use actix_web::{HttpResponse, web};
use srv_core::{
    api::server::{Features, Health, ServerStatus},
    host::{feed_store, video},
};

use super::Authed;
use crate::{AppState, error::HttpError, with_host};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub async fn health(state: web::Data<AppState>) -> web::Json<Health> {
    web::Json(Health {
        version: VERSION.into(),
        uptime_secs: state.started.elapsed().as_secs(),
        build: srv_core::BUILD_ID.into(),
        features: Features { server_control: true, transcoding: state.config.transcode.enabled },
    })
}

pub async fn status(state: web::Data<AppState>, authed: Authed) -> Result<web::Json<ServerStatus>, HttpError> {
    authed.require_admin()?;
    let (feeds, videos) = with_host(&state, |host| Ok((feed_store::list(host)?.len() as u64, video::count(host)?))).await?;
    let config = &state.config;
    Ok(web::Json(ServerStatus {
        version: VERSION.into(),
        uptime_secs: state.started.elapsed().as_secs(),
        pid: std::process::id(),
        public_url: config.public_url.clone(),
        bind: config.server.bind.clone(),
        port: config.server.port,
        feeds,
        videos,
    }))
}

pub async fn shutdown(state: web::Data<AppState>, authed: Authed) -> Result<HttpResponse, HttpError> {
    authed.require_admin()?;
    let handle = state.server.get().cloned().ok_or_else(|| HttpError::unavailable("server is still starting"))?;
    slog::info!(state.log, "Shutdown requested by {}", authed.fingerprint);
    // After this response is sent: graceful, so in-flight streams finish.
    actix_web::rt::spawn(async move { handle.stop(true).await });
    Ok(HttpResponse::NoContent().finish())
}
