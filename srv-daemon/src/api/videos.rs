//! Video management and uploads. Types and the upload format in `srv_core::api::videos`.
use actix_multipart::{Field, Multipart};
use actix_web::{HttpResponse, web};
use futures::TryStreamExt as _;
use srv_core::{
    api::videos::{META_PART, THUMBNAIL_PART, VIDEO_PART, VideoInfo, VideoMetadata},
    host::{Host, feed_store, video::{self, StagedUpload}},
    protocol::MAX_IMAGE_BYTES,
};

use super::{Authed, feeds::owned};
use crate::{AppState, error::HttpError, with_host};

type Json<T> = Result<web::Json<T>, HttpError>;

const MAX_META_BYTES: usize = 256 * 1024;

/// The video, if `authed` may manage it (owns its feed, or is an admin).
fn owned_video(host: &Host, id: &str, authed: &Authed) -> srv_core::Result<VideoInfo> {
    let video = video::require(host, id)?;
    authed.require_owner(&feed_store::require(host, &video.feed)?.owner)?;
    Ok(video)
}

pub async fn list(state: web::Data<AppState>, authed: Authed, slug: web::Path<String>) -> Json<Vec<VideoInfo>> {
    let videos = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        video::list(host, &slug)
    })
    .await?;
    Ok(web::Json(videos))
}

async fn read_small(mut field: Field, limit: usize) -> Result<Vec<u8>, HttpError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = field.try_next().await.map_err(bad_multipart)? {
        if bytes.len() + chunk.len() > limit {
            return Err(HttpError::bad_request(format!("\"{}\" part is too large", field.name().unwrap_or("?"))));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn bad_multipart(e: actix_multipart::MultipartError) -> HttpError {
    HttpError::bad_request(format!("bad upload: {e}"))
}

/// Streams the video to disk as it arrives. If the client disconnects or anything fails,
/// the [`StagedUpload`] is dropped and deletes what it wrote.
// TODO: move the blocking file writes off the request thread (they're small, but add up).
pub async fn upload(
    state: web::Data<AppState>,
    authed: Authed,
    slug: web::Path<String>,
    mut payload: Multipart,
) -> Json<VideoInfo> {
    let host = Host::open(state.config.clone())?;
    owned(&host, &slug, &authed)?;

    let mut meta: Option<VideoMetadata> = None;
    let mut thumbnail: Option<Vec<u8>> = None;
    let mut upload: Option<StagedUpload> = None;

    while let Some(mut field) = payload.try_next().await.map_err(bad_multipart)? {
        match field.name() {
            Some(META_PART) => {
                let bytes = read_small(field, MAX_META_BYTES).await?;
                meta = Some(serde_json::from_slice(&bytes).map_err(|e| HttpError::bad_request(format!("bad metadata: {e}")))?);
            }
            Some(THUMBNAIL_PART) => thumbnail = Some(read_small(field, MAX_IMAGE_BYTES).await?),
            Some(VIDEO_PART) => {
                if meta.is_none() {
                    return Err(HttpError::bad_request(format!("send the \"{META_PART}\" part before \"{VIDEO_PART}\"")));
                }
                let mut staged = StagedUpload::new(&host, &slug)?;
                while let Some(chunk) = field.try_next().await.map_err(bad_multipart)? {
                    staged.write(&chunk)?;
                }
                upload = Some(staged);
            }
            other => return Err(HttpError::bad_request(format!("unexpected part {other:?}"))),
        }
    }

    let (Some(upload), Some(meta)) = (upload, meta) else {
        return Err(HttpError::bad_request(format!("an upload needs \"{META_PART}\" and \"{VIDEO_PART}\" parts")));
    };
    // Inspecting the file runs ffprobe.
    let video = with_host(&state, move |host| upload.commit(host, meta, thumbnail.as_deref())).await?;
    slog::info!(state.log, "Published {} to {}", video.id, video.feed);
    Ok(web::Json(video))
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
