//! Handlers for the management API. Each file mirrors `srv_core::api::<same name>`, which
//! holds the route paths and request/response types.
use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware::from_fn,
    routing::{get, post, put},
};
use srv_core::{api as spec, protocol::MAX_IMAGE_BYTES};

use crate::{Engine, cors};

pub mod access;
pub mod auth;
pub mod feeds;
pub mod server;
pub mod social;
pub mod uploads;
pub mod videos;

pub use auth::{AuthState, Authed, Viewer};

/// The most a request to the API can send, unless its route says otherwise.
const MAX_BODY_BYTES: usize = 1024 * 1024;

pub fn routes() -> Router<Engine> {
    // The default limit is too small for images, and imported lists can be long.
    let image_limit = || DefaultBodyLimit::max(MAX_IMAGE_BYTES);
    Router::new()
        .route(spec::server::HEALTH, get(server::health))
        .route(spec::server::STATUS, get(server::status))
        .route(spec::server::SHUTDOWN, post(server::shutdown))
        .route(spec::auth::CHALLENGE, post(auth::challenge))
        .route(spec::auth::TOKEN, post(auth::token))
        .route(spec::access::ACCESS, get(access::get).put(access::set_mode))
        .route(spec::access::ACCESS_LIST, put(access::set_list).layer(DefaultBodyLimit::max(spec::access::MAX_LIST_BYTES)))
        .route(spec::feeds::FEEDS, get(feeds::list).post(feeds::create))
        .route(spec::feeds::FEED, get(feeds::get).put(feeds::update).delete(feeds::remove))
        .route(spec::feeds::FEED_IMAGE, put(feeds::set_image).delete(feeds::remove_image).layer(image_limit()))
        .route(spec::videos::FEED_VIDEOS, get(videos::list))
        .route(spec::uploads::FEED_UPLOADS, post(uploads::create))
        .route(spec::uploads::UPLOAD, get(uploads::get).delete(uploads::abort))
        .route(spec::uploads::PARTS, post(uploads::part_urls))
        .route(spec::uploads::PART, put(uploads::put_part))
        .route(spec::uploads::COMPLETE, post(uploads::complete))
        .route(spec::videos::VIDEO, put(videos::update).delete(videos::remove))
        .route(spec::videos::VIDEO_THUMBNAIL, put(videos::set_thumbnail).layer(image_limit()))
        .route(spec::social::COMMENTS, get(social::list_comments).post(social::add_comment).layer(from_fn(cors::reading)))
        .route(spec::social::COMMENT, axum::routing::delete(social::delete_comment))
        .route(spec::social::COMMENT_RATING, put(social::rate_comment))
        .route(spec::social::RATING, get(social::get_rating).put(social::rate).layer(from_fn(cors::reading)))
        .route(spec::social::VIEWS, get(social::get_views).post(social::record_view).layer(from_fn(cors::reading_and_posting)))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

#[cfg(test)]
mod tests;
