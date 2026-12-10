//! Comments, ratings and views. Types and the signing rules in `srv_core::api::social`.
//!
//! Every route checks the feed's access rules (`srv_core::host::access`): commenting and
//! rating need an account that isn't blocked (or, on members-only feeds, is listed); reading
//! is open on public feeds and members-only otherwise.
use axum::{Json, extract::{Path, State}, http::StatusCode};
use srv_core::{
    Error, account,
    api::social::{Comment, NewComment, RateRequest, RatingSummary, Views},
    host::{
        Host,
        access::{self, Action},
        feed_store, social, video,
    },
};

use super::{Authed, Viewer, auth::audiences};
use crate::{Engine, error::{HttpError, JsonBody}, with_host};

type Reply<T> = Result<Json<T>, HttpError>;

/// Something signed must be signed by the account that's logged in, so a stolen token can't
/// post as anyone else, and someone else's signed comment can't be resubmitted by you.
fn require_signer(authed: &Authed, public_key: &str) -> srv_core::Result<()> {
    if account::fingerprint(&account::public_key_from_pem(public_key)?) == authed.fingerprint {
        Ok(())
    } else {
        Err(Error::Forbidden("this was signed by a different account than the one logged in".into()))
    }
}

/// Checks `viewer` may `action` the video's feed, returning their fingerprint (if known).
fn check_video(host: &Host, state: &Engine, viewer: &Viewer, video_id: &str, action: Action) -> srv_core::Result<Option<String>> {
    let feed = feed_store::require(host, &video::require(host, video_id)?.feed)?;
    let who = viewer.fingerprint(&state.auth, &feed.slug);
    access::require(host, &feed, who.as_deref(), action)?;
    Ok(who)
}

/// Readable by anyone on public feeds, members on others. Logged-in callers also get their
/// own rating of each comment.
pub async fn list_comments(State(state): State<Engine>, viewer: Viewer, Path(id): Path<String>) -> Reply<Vec<Comment>> {
    let st = state.clone();
    let comments = with_host(&state, move |host| {
        let who = check_video(host, &st, &viewer, &id, Action::Watch)?;
        social::list_comments(host, &id, who.as_deref())
    })
    .await?;
    Ok(Json(comments))
}

pub async fn add_comment(
    State(state): State<Engine>,
    authed: Authed,
    Path(id): Path<String>,
    JsonBody(comment): JsonBody<NewComment>,
) -> Reply<Comment> {
    require_signer(&authed, &comment.public_key)?;
    let audiences = audiences(&state.config).to_vec();
    let comment = with_host(&state, move |host| {
        access::require_for_video(host, &id, Some(&authed.fingerprint), Action::Interact)?;
        social::add_comment(host, &id, &comment, &audiences)
    })
    .await?;
    Ok(Json(comment))
}

pub async fn delete_comment(
    State(state): State<Engine>,
    authed: Authed,
    Path(cid): Path<String>,
) -> Result<StatusCode, HttpError> {
    with_host(&state, move |host| {
        let comment = social::get_comment(host, &cid)?.ok_or_else(|| Error::NotFound(format!("comment \"{cid}\"")))?;
        if comment.author != authed.fingerprint {
            let feed = video::require(host, &comment.video)?.feed;
            authed.require_owner(&feed_store::require(host, &feed)?.owner)?;
        }
        social::delete_comment(host, &cid)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Readable by anyone on public feeds, members on others. Logged-in callers also get their
/// own rating.
pub async fn get_rating(State(state): State<Engine>, viewer: Viewer, Path(id): Path<String>) -> Reply<RatingSummary> {
    let st = state.clone();
    let rating = with_host(&state, move |host| {
        let who = check_video(host, &st, &viewer, &id, Action::Watch)?;
        social::rating_summary(host, &id, who.as_deref())
    })
    .await?;
    Ok(Json(rating))
}

pub async fn rate(
    State(state): State<Engine>,
    authed: Authed,
    Path(id): Path<String>,
    JsonBody(rating): JsonBody<RateRequest>,
) -> Reply<RatingSummary> {
    require_signer(&authed, &rating.public_key)?;
    let audiences = audiences(&state.config).to_vec();
    let rating = with_host(&state, move |host| {
        access::require_for_video(host, &id, Some(&authed.fingerprint), Action::Interact)?;
        social::rate(host, &id, &rating, &audiences)
    })
    .await?;
    Ok(Json(rating))
}

pub async fn rate_comment(
    State(state): State<Engine>,
    authed: Authed,
    Path(cid): Path<String>,
    JsonBody(rating): JsonBody<RateRequest>,
) -> Reply<RatingSummary> {
    require_signer(&authed, &rating.public_key)?;
    let audiences = audiences(&state.config).to_vec();
    let rating = with_host(&state, move |host| {
        let comment = social::get_comment(host, &cid)?.ok_or_else(|| Error::NotFound(format!("comment \"{cid}\"")))?;
        access::require_for_video(host, &comment.video, Some(&authed.fingerprint), Action::Interact)?;
        social::rate_comment(host, &cid, &rating, &audiences)
    })
    .await?;
    Ok(Json(rating))
}

pub async fn get_views(State(state): State<Engine>, viewer: Viewer, Path(id): Path<String>) -> Reply<Views> {
    let st = state.clone();
    let views = with_host(&state, move |host| {
        check_video(host, &st, &viewer, &id, Action::Watch)?;
        social::views(host, &id)
    })
    .await?;
    Ok(Json(views))
}

pub async fn record_view(State(state): State<Engine>, viewer: Viewer, Path(id): Path<String>) -> Reply<Views> {
    let st = state.clone();
    let views = with_host(&state, move |host| {
        check_video(host, &st, &viewer, &id, Action::Watch)?;
        social::record_view(host, &id)
    })
    .await?;
    Ok(Json(views))
}
