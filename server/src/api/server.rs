//! Health, status and shutdown. Types in `srv_core::api::server`.
use axum::{Json, extract::State, http::StatusCode};
use srv_core::{
    api::server::{Features, Health, ServerStatus},
    host::{feed_store, video},
};

use super::Authed;
use crate::{Engine, error::HttpError, with_host};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub async fn health(State(state): State<Engine>, authed: Authed) -> Result<Json<Health>, HttpError> {
    authed.require_admin()?;
    Ok(Json(Health {
        version: VERSION.into(),
        uptime_secs: state.started.elapsed().as_secs(),
        build: srv_core::BUILD_ID.into(),
        features: Features { server_control: state.shutdown.is_some(), transcoding: state.config.transcode.enabled },
    }))
}

pub async fn status(State(state): State<Engine>, authed: Authed) -> Result<Json<ServerStatus>, HttpError> {
    authed.require_admin()?;
    let (feeds, videos) = with_host(&state, |host| Ok((feed_store::list(host)?.len() as u64, video::count(host)?))).await?;
    let config = &state.config;
    Ok(Json(ServerStatus {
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

pub async fn shutdown(State(state): State<Engine>, authed: Authed) -> Result<StatusCode, HttpError> {
    authed.require_admin()?;
    let shutdown = state.shutdown.as_ref().ok_or_else(|| HttpError::not_found("this host can't be stopped from here"))?;
    tracing::info!("Shutdown requested by {}", authed.fingerprint);
    shutdown.cancel();
    Ok(StatusCode::NO_CONTENT)
}
