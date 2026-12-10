//! Feed management. Types in `srv_core::api::feeds`.
use axum::{Json, body::Bytes, extract::{Path, State}, http::StatusCode};
use srv_core::{
    Error, account,
    api::feeds::{CreateFeed, FeedFields, FeedInfo},
    host::{Host, feed_store},
};

use super::Authed;
use crate::{Engine, error::{HttpError, JsonBody}, with_host};

type Reply<T> = Result<Json<T>, HttpError>;

/// The feed, if `authed` may manage it.
pub(super) fn owned(host: &Host, slug: &str, authed: &Authed) -> srv_core::Result<FeedInfo> {
    let feed = feed_store::require(host, slug)?;
    authed.require_owner(&feed.owner)?;
    Ok(feed)
}

pub async fn list(State(state): State<Engine>, authed: Authed) -> Reply<Vec<FeedInfo>> {
    let feeds = with_host(&state, move |host| {
        if authed.is_admin { feed_store::list(host) } else { feed_store::list_owned(host, &authed.fingerprint) }
    })
    .await?;
    Ok(Json(feeds))
}

pub async fn create(State(state): State<Engine>, authed: Authed, JsonBody(req): JsonBody<CreateFeed>) -> Reply<FeedInfo> {
    authed.require_admin()?;
    let CreateFeed { slug, owner_key, fields } = req;
    let owner = account::public_key_from_pem(&owner_key)?;
    if account::fingerprint(&owner) != authed.fingerprint {
        return Err(Error::Forbidden("feeds can only be created for your own key".into()).into());
    }
    Ok(Json(with_host(&state, move |host| feed_store::create(host, &slug, &owner, fields)).await?))
}

pub async fn get(State(state): State<Engine>, authed: Authed, Path(slug): Path<String>) -> Reply<FeedInfo> {
    Ok(Json(with_host(&state, move |host| owned(host, &slug, &authed)).await?))
}

pub async fn update(
    State(state): State<Engine>,
    authed: Authed,
    Path(slug): Path<String>,
    JsonBody(fields): JsonBody<FeedFields>,
) -> Reply<FeedInfo> {
    let feed = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::update(host, &slug, fields)
    })
    .await?;
    Ok(Json(feed))
}

pub async fn set_image(
    State(state): State<Engine>,
    authed: Authed,
    Path(slug): Path<String>,
    body: Bytes,
) -> Reply<FeedInfo> {
    let feed = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::set_image(host, &slug, &body)
    })
    .await?;
    Ok(Json(feed))
}

pub async fn remove_image(State(state): State<Engine>, authed: Authed, Path(slug): Path<String>) -> Reply<FeedInfo> {
    let feed = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::remove_image(host, &slug)
    })
    .await?;
    Ok(Json(feed))
}

pub async fn remove(State(state): State<Engine>, authed: Authed, Path(slug): Path<String>) -> Result<StatusCode, HttpError> {
    with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::remove(host, &slug)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
