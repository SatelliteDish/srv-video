//! A feed's access mode and lists. Types in `srv_core::api::access`.
use actix_web::web;
use srv_core::{
    api::access::{AccessEntry, AccessLists, ListKind, SetAccess},
    host::access,
};

use super::{Authed, feeds::owned};
use crate::{AppState, error::HttpError, with_host};

type Json<T> = Result<web::Json<T>, HttpError>;

pub async fn get(state: web::Data<AppState>, authed: Authed, slug: web::Path<String>) -> Json<AccessLists> {
    let lists = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        access::lists(host, &slug)
    })
    .await?;
    Ok(web::Json(lists))
}

pub async fn set_mode(
    state: web::Data<AppState>,
    authed: Authed,
    slug: web::Path<String>,
    req: web::Json<SetAccess>,
) -> Json<AccessLists> {
    let lists = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        access::set_access(host, &slug, req.access)?;
        access::lists(host, &slug)
    })
    .await?;
    slog::info!(state.log, "Feed access changed");
    Ok(web::Json(lists))
}

pub async fn set_list(
    state: web::Data<AppState>,
    authed: Authed,
    path: web::Path<(String, String)>,
    entries: web::Json<Vec<AccessEntry>>,
) -> Json<AccessLists> {
    let (slug, kind) = path.into_inner();
    let kind: ListKind = kind.parse()?;
    let lists = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        access::replace(host, &slug, kind, entries.into_inner())?;
        access::lists(host, &slug)
    })
    .await?;
    Ok(web::Json(lists))
}
