//! Video management. Types in `srv_core::api::videos`, and uploading is in [`super::uploads`].
use actix_web::{HttpResponse, web};
use srv_core::{
    api::videos::{MAX_PAGE, VideoInfo, VideoMetadata, VideoPage},
    host::{Host, feed_store, video},
};

use super::{Authed, feeds::owned};
use crate::{AppState, error::HttpError, with_host};

type Json<T> = Result<web::Json<T>, HttpError>;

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

pub async fn list(state: web::Data<AppState>, authed: Authed, slug: web::Path<String>, query: web::Query<PageQuery>) -> Json<VideoPage> {
    let page = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        video::page(host, &slug, query.limit.unwrap_or(MAX_PAGE), query.after.as_deref())
    })
    .await?;
    Ok(web::Json(page))
}

pub async fn update(
    state: web::Data<AppState>,
    authed: Authed,
    id: web::Path<String>,
    meta: web::Json<VideoMetadata>,
) -> Json<VideoInfo> {
    let video = with_host(&state, move |host| {
        owned_video(host, &id, &authed)?;
        video::update_metadata(host, &id, meta.into_inner())
    })
    .await?;
    Ok(web::Json(video))
}

pub async fn set_thumbnail(
    state: web::Data<AppState>,
    authed: Authed,
    id: web::Path<String>,
    body: web::Bytes,
) -> Json<VideoInfo> {
    let video = with_host(&state, move |host| {
        owned_video(host, &id, &authed)?;
        video::set_thumbnail(host, &id, &body)
    })
    .await?;
    Ok(web::Json(video))
}

pub async fn remove(state: web::Data<AppState>, authed: Authed, id: web::Path<String>) -> Result<HttpResponse, HttpError> {
    with_host(&state, move |host| {
        owned_video(host, &id, &authed)?;
        video::remove(host, &id)
    })
    .await?;
    Ok(HttpResponse::NoContent().finish())
}
