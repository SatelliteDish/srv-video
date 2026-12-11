//! Video management. Types in `srv_core::api::videos`, and uploading is in [`super::uploads`].
use axum::{Json, body::Bytes, extract::{Path, Query, State}, http::StatusCode};
use srv_core::{
    api::videos::{MAX_PAGE, VideoInfo, VideoMetadata, VideoPage},
    host::{Host, feed_store, video},
};

use super::{Authed, feeds::owned};
use crate::{Engine, error::{HttpError, JsonBody}, with_host};

type Reply<T> = Result<Json<T>, HttpError>;

/// The video, if `authed` may manage it (owns its feed, or is an admin).
fn owned_video(host: &Host, id: &str, authed: &Authed) -> srv_core::Result<VideoInfo> {
    let video = video::require(host, id)?;
    authed.require_owner(&feed_store::require(host, &video.feed)?.owner)?;
    Ok(video)
}

#[derive(serde::Deserialize)]
pub struct PageQuery {
    limit: Option<usize>,
    after: Option<String>,
}

pub async fn list(State(state): State<Engine>, authed: Authed, Path(slug): Path<String>, Query(query): Query<PageQuery>) -> Reply<VideoPage> {
    let page = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        video::page(host, &slug, query.limit.unwrap_or(MAX_PAGE), query.after.as_deref())
    })
    .await?;
    Ok(Json(page))
}

pub async fn update(
    State(state): State<Engine>,
    authed: Authed,
    Path(id): Path<String>,
    JsonBody(meta): JsonBody<VideoMetadata>,
) -> Reply<VideoInfo> {
    let video = with_host(&state, move |host| {
        owned_video(host, &id, &authed)?;
        video::update_metadata(host, &id, meta)
    })
    .await?;
    Ok(Json(video))
}

pub async fn set_thumbnail(
    State(state): State<Engine>,
    authed: Authed,
    Path(id): Path<String>,
    body: Bytes,
) -> Reply<VideoInfo> {
    let video = with_host(&state, move |host| {
        owned_video(host, &id, &authed)?;
        video::set_thumbnail(host, &id, &body)
    })
    .await?;
    Ok(Json(video))
}

pub async fn remove(State(state): State<Engine>, authed: Authed, Path(id): Path<String>) -> Result<StatusCode, HttpError> {
    with_host(&state, move |host| {
        owned_video(host, &id, &authed)?;
        video::remove(host, &id)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
