//! Uploading in parts. Types and the steps in `srv_core::api::uploads`.
//!
//! Parts come straight here, with a key in the URL instead of a login. Other hosts could send them
//! to an object store instead, and clients can't tell the difference.
use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header::{CONTENT_LENGTH, ETAG}},
    response::{IntoResponse, Response},
};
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
use crate::{Engine, error::{HttpError, JsonBody}, with_host};

type Reply<T> = Result<Json<T>, HttpError>;

/// The upload, if `authed` may manage it.
fn owned_upload(host: &Host, id: &str, authed: &Authed) -> srv_core::Result<UploadSession> {
    let session = upload::require(host, id)?;
    authed.require_owner(&feed_store::require(host, &session.feed)?.owner)?;
    Ok(session)
}

pub async fn create(State(state): State<Engine>, authed: Authed, Path(slug): Path<String>, JsonBody(req): JsonBody<CreateUpload>) -> Reply<UploadSession> {
    let session = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        upload::create(host, &slug, &req.meta, req.size)
    })
    .await?;
    Ok(Json(session))
}

pub async fn get(State(state): State<Engine>, authed: Authed, Path(id): Path<String>) -> Reply<UploadSession> {
    Ok(Json(with_host(&state, move |host| owned_upload(host, &id, &authed)).await?))
}

pub async fn abort(State(state): State<Engine>, authed: Authed, Path(id): Path<String>) -> Result<StatusCode, HttpError> {
    with_host(&state, move |host| {
        owned_upload(host, &id, &authed)?;
        upload::abort(host, &id)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn part_urls(State(state): State<Engine>, authed: Authed, Path(id): Path<String>, JsonBody(req): JsonBody<PartsRequest>) -> Reply<PartUrls> {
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
    Ok(Json(urls))
}

#[derive(Deserialize)]
pub struct PartQuery {
    key: Option<String>,
}

/// Writes one part where it belongs, recording it only once all of it has arrived.
pub async fn put_part(
    State(state): State<Engine>,
    Path((id, number)): Path<(String, String)>,
    Query(query): Query<PartQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, HttpError> {
    let number: u64 = number.parse().map_err(|_| HttpError::not_found(format!("part \"{number}\"")))?;
    let target = {
        let (id, key) = (id.clone(), query.key.unwrap_or_default());
        with_host(&state, move |host| upload::part_target(host, &id, number, &key)).await?
    };
    let wrong_size = || HttpError::bad_request(format!("part {number} should be {} bytes", target.size));
    let announced = headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if announced.is_some_and(|length| length != target.size) {
        return Err(wrong_size());
    }

    let mut file = OpenOptions::new().write(true).open(&target.path).await.map_err(srv_core::Error::from)?;
    file.seek(SeekFrom::Start(target.offset)).await.map_err(srv_core::Error::from)?;
    let (mut hash, mut received) = (Sha256::new(), 0);
    let mut chunks = body.into_data_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|e| HttpError::bad_request(format!("bad upload: {e}")))?;
        received += chunk.len() as u64;
        if received > target.size {
            return Err(wrong_size());
        }
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(srv_core::Error::from)?;
    }
    if received != target.size {
        return Err(wrong_size());
    }
    file.flush().await.map_err(srv_core::Error::from)?;
    file.sync_all().await.map_err(srv_core::Error::from)?;

    let digest: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    let etag = format!("\"{digest}\"");
    let recorded = etag.clone();
    with_host(&state, move |host| upload::record_part(host, &id, number, &recorded)).await?;
    Ok(([(ETAG, etag)], StatusCode::OK).into_response())
}

pub async fn complete(State(state): State<Engine>, authed: Authed, Path(id): Path<String>, JsonBody(req): JsonBody<CompleteUpload>) -> Reply<VideoInfo> {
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
    tracing::info!("Published {} to {}", video.id, video.feed);
    Ok(Json(video))
}
