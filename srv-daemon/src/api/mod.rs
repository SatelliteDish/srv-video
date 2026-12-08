//! Handlers for the management API. Each file mirrors `srv_core::api::<same name>`, which
//! holds the route paths and request/response types.
use actix_web::web;
use srv_core::{api as spec, protocol::MAX_IMAGE_BYTES};

use crate::error::HttpError;

pub mod auth;
pub mod feeds;
pub mod server;
pub mod videos;

pub use auth::{AuthState, Authed};

pub fn routes(cfg: &mut web::ServiceConfig) {
    cfg.app_data(
        web::JsonConfig::default()
            .limit(1024 * 1024)
            .error_handler(|e, _| HttpError::bad_request(e.to_string()).into()),
    )
    .route(spec::server::HEALTH, web::get().to(server::health))
    .route(spec::server::STATUS, web::get().to(server::status))
    .route(spec::server::SHUTDOWN, web::post().to(server::shutdown))
    .route(spec::auth::CHALLENGE, web::post().to(auth::challenge))
    .route(spec::auth::TOKEN, web::post().to(auth::token))
    .service(
        web::resource(spec::feeds::FEEDS)
            .route(web::get().to(feeds::list))
            .route(web::post().to(feeds::create)),
    )
    .service(
        web::resource(spec::feeds::FEED)
            .route(web::get().to(feeds::get))
            .route(web::put().to(feeds::update))
            .route(web::delete().to(feeds::remove)),
    )
    .service(
        web::resource(spec::feeds::FEED_IMAGE)
            // The default body limit (256 KiB) is too small for images.
            .app_data(web::PayloadConfig::new(MAX_IMAGE_BYTES))
            .route(web::put().to(feeds::set_image))
            .route(web::delete().to(feeds::remove_image)),
    )
    .service(
        web::resource(spec::videos::FEED_VIDEOS)
            .route(web::get().to(videos::list))
            .route(web::post().to(videos::upload)),
    )
    .service(
        web::resource(spec::videos::VIDEO)
            .route(web::put().to(videos::update))
            .route(web::delete().to(videos::remove)),
    );
}

#[cfg(test)]
pub(crate) mod tests;
