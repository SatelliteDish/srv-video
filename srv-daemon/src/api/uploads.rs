//! Uploading in parts. Types and the steps in `srv_core::api::uploads`.
//!
//! Parts come straight here, with a key in the URL instead of a login. Other hosts could send them
//! to an object store instead, and clients can't tell the difference.
use actix_web::{HttpRequest, HttpResponse, http::header::{CONTENT_LENGTH, ETAG}, web};
use futures::StreamExt as _;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use srv_core::{
    api::{
        self as spec,
        uploads::{CompleteUpload, CreateUpload, MAX_PART_URLS, PartUrl, PartUrls, PartsRequest, UploadSession},
        videos::VideoInfo,
    },
    host::{Host, feed_store, upload},
};
use std::io::SeekFrom;
use tokio::{fs::OpenOptions, io::{AsyncSeekExt as _, AsyncWriteExt as _}};

use super::{Authed, feeds::owned};
use crate::{AppState, error::HttpError, with_host};

type Json<T> = Result<web::Json<T>, HttpError>;

/// The upload, if `authed` may manage it.
fn owned_upload(host: &Host, id: &str, authed: &Authed) -> srv_core::Result<UploadSession> {
    let session = upload::require(host, id)?;
    authed.require_owner(&feed_store::require(host, &session.feed)?.owner)?;
    Ok(session)
}

pub async fn create(state: web::Data<AppState>, authed: Authed, slug: web::Path<String>, req: web::Json<CreateUpload>) -> Json<UploadSession> {
    let session = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        upload::create(host, &slug, &req.meta, req.size)
    })
    .await?;
    Ok(web::Json(session))
}

pub async fn get(state: web::Data<AppState>, authed: Authed, id: web::Path<String>) -> Json<UploadSession> {
    Ok(web::Json(with_host(&state, move |host| owned_upload(host, &id, &authed)).await?))
}

pub async fn abort(state: web::Data<AppState>, authed: Authed, id: web::Path<String>) -> Result<HttpResponse, HttpError> {
    with_host(&state, move |host| {
        owned_upload(host, &id, &authed)?;
        upload::abort(host, &id)
    })
    .await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn part_urls(state: web::Data<AppState>, authed: Authed, id: web::Path<String>, req: web::Json<PartsRequest>) -> Json<PartUrls> {
    if req.numbers.len() > MAX_PART_URLS {
        return Err(HttpError::bad_request(format!("ask for at most {MAX_PART_URLS} parts at once")));
    }
    let urls = with_host(&state, move |host| {
        let session = owned_upload(host, &id, &authed)?;
        let key = upload::part_key(host, &id)?;
        let parts = req
            .numbers
            .iter()
            .map(|&number| {
                upload::part_target(host, &id, number, &key)?;
                // Relative, so it works however the client reached this host.
                let url = format!("{}/{number}?key={key}", spec::path(spec::uploads::PARTS, "{id}", &id));
                Ok(PartUrl { number, url })
            })
            .collect::<srv_core::Result<_>>()?;
        Ok(PartUrls { parts, expires_at: session.expires_at })
    })
    .await?;
    Ok(web::Json(urls))
}

#[derive(Deserialize)]
pub struct PartQuery {
    key: String,
}

/// Writes one part where it belongs, recording it only once all of it has arrived.
pub async fn put_part(
    state: web::Data<AppState>,
    path: web::Path<(String, u64)>,
    query: web::Query<PartQuery>,
    req: HttpRequest,
    mut payload: web::Payload,
) -> Result<HttpResponse, HttpError> {
    let (id, number) = path.into_inner();
    let target = {
        let (id, key) = (id.clone(), query.into_inner().key);
        with_host(&state, move |host| upload::part_target(host, &id, number, &key)).await?
    };
    let wrong_size = || HttpError::bad_request(format!("part {number} should be {} bytes", target.size));
    let announced = req.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if announced.is_some_and(|length| length != target.size) {
        return Err(wrong_size());
    }

    let mut file = OpenOptions::new().write(true).open(&target.path).await.map_err(|e| srv_core::Error::from(e))?;
    file.seek(SeekFrom::Start(target.offset)).await.map_err(|e| srv_core::Error::from(e))?;
    let (mut hash, mut received) = (Sha256::new(), 0);
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|e| HttpError::bad_request(format!("bad upload: {e}")))?;
        received += chunk.len() as u64;
        if received > target.size {
            return Err(wrong_size());
        }
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| srv_core::Error::from(e))?;
    }
    if received != target.size {
        return Err(wrong_size());
    }
    file.flush().await.map_err(|e| srv_core::Error::from(e))?;
    file.sync_all().await.map_err(|e| srv_core::Error::from(e))?;

    let digest: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    let etag = format!("\"{digest}\"");
    let recorded = etag.clone();
    with_host(&state, move |host| upload::record_part(host, &id, number, &recorded)).await?;
    Ok(HttpResponse::Ok().insert_header((ETAG, etag)).finish())
}

pub async fn complete(state: web::Data<AppState>, authed: Authed, id: web::Path<String>, req: web::Json<CompleteUpload>) -> Json<VideoInfo> {
    let video = with_host(&state, move |host| {
        // Once finished there's no upload left, only its video, which has the same owner.
        let feed = match upload::require(host, &id) {
            Ok(session) => session.feed,
            Err(_) => srv_core::host::video::require(host, &id).map_err(|_| srv_core::Error::NotFound(format!("upload \"{id}\"")))?.feed,
        };
        authed.require_owner(&feed_store::require(host, &feed)?.owner)?;
        upload::complete(host, &id, &req.parts)
    })
    .await?;
    slog::info!(state.log, "Published {} to {}", video.id, video.feed);
    Ok(web::Json(video))
}
