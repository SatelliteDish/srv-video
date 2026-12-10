//! Feed management. Types in `srv_core::api::feeds`.
use actix_web::{HttpResponse, web};
use srv_core::{
    Error, account,
    api::feeds::{CreateFeed, FeedFields, FeedInfo},
    host::{Host, feed_store},
};

use super::Authed;
use crate::{AppState, error::HttpError, with_host};

type Json<T> = Result<web::Json<T>, HttpError>;

/// The feed, if `authed` may manage it.
pub(super) fn owned(host: &Host, slug: &str, authed: &Authed) -> srv_core::Result<FeedInfo> {
    let feed = feed_store::require(host, slug)?;
    authed.require_owner(&feed.owner)?;
    Ok(feed)
}

pub async fn list(state: web::Data<AppState>, authed: Authed) -> Json<Vec<FeedInfo>> {
    let feeds = with_host(&state, move |host| {
        if authed.is_admin { feed_store::list(host) } else { feed_store::list_owned(host, &authed.fingerprint) }
    })
    .await?;
    Ok(web::Json(feeds))
}

pub async fn create(state: web::Data<AppState>, authed: Authed, req: web::Json<CreateFeed>) -> Json<FeedInfo> {
    authed.require_admin()?;
    let CreateFeed { slug, owner_key, fields } = req.into_inner();
    let owner = account::public_key_from_pem(&owner_key)?;
    if account::fingerprint(&owner) != authed.fingerprint {
        return Err(Error::Forbidden("feeds can only be created for your own key".into()).into());
    }
    Ok(web::Json(with_host(&state, move |host| feed_store::create(host, &slug, &owner, fields)).await?))
}

pub async fn get(state: web::Data<AppState>, authed: Authed, slug: web::Path<String>) -> Json<FeedInfo> {
    Ok(web::Json(with_host(&state, move |host| owned(host, &slug, &authed)).await?))
}

pub async fn update(
    state: web::Data<AppState>,
    authed: Authed,
    slug: web::Path<String>,
    fields: web::Json<FeedFields>,
) -> Json<FeedInfo> {
    let feed = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::update(host, &slug, fields.into_inner())
    })
    .await?;
    Ok(web::Json(feed))
}

pub async fn set_image(
    state: web::Data<AppState>,
    authed: Authed,
    slug: web::Path<String>,
    body: web::Bytes,
) -> Json<FeedInfo> {
    let feed = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::set_image(host, &slug, &body)
    })
    .await?;
    Ok(web::Json(feed))
}

pub async fn remove_image(state: web::Data<AppState>, authed: Authed, slug: web::Path<String>) -> Json<FeedInfo> {
    let feed = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::remove_image(host, &slug)
    })
    .await?;
    Ok(web::Json(feed))
}

pub async fn remove(state: web::Data<AppState>, authed: Authed, slug: web::Path<String>) -> Result<HttpResponse, HttpError> {
    with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        feed_store::remove(host, &slug)
    })
    .await?;
    Ok(HttpResponse::NoContent().finish())
}
