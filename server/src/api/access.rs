//! A feed's access mode and lists. Types in `srv_core::api::access`.
use axum::{Json, extract::{Path, State}};
use srv_core::{
    api::access::{AccessEntry, AccessLists, ListKind, SetAccess},
    host::access,
};

use super::{Authed, feeds::owned};
use crate::{Engine, error::{HttpError, JsonBody}, with_host};

type Reply<T> = Result<Json<T>, HttpError>;

pub async fn get(State(state): State<Engine>, authed: Authed, Path(slug): Path<String>) -> Reply<AccessLists> {
    let lists = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        access::lists(host, &slug)
    })
    .await?;
    Ok(Json(lists))
}

pub async fn set_mode(
    State(state): State<Engine>,
    authed: Authed,
    Path(slug): Path<String>,
    JsonBody(req): JsonBody<SetAccess>,
) -> Reply<AccessLists> {
    let lists = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        access::set_access(host, &slug, req.access)?;
        access::lists(host, &slug)
    })
    .await?;
    tracing::info!("Feed access changed");
    Ok(Json(lists))
}

pub async fn set_list(
    State(state): State<Engine>,
    authed: Authed,
    Path((slug, kind)): Path<(String, String)>,
    JsonBody(entries): JsonBody<Vec<AccessEntry>>,
) -> Reply<AccessLists> {
    let kind: ListKind = kind.parse()?;
    let lists = with_host(&state, move |host| {
        owned(host, &slug, &authed)?;
        access::replace(host, &slug, kind, entries)?;
        access::lists(host, &slug)
    })
    .await?;
    Ok(Json(lists))
}
