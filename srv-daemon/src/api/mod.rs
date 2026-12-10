//! Handlers for the management API. Each file mirrors `srv_core::api::<same name>`, which
//! holds the route paths and request/response types.
use actix_web::web;
use srv_core::{api as spec, protocol::MAX_IMAGE_BYTES};

use crate::error::HttpError;

pub mod access;
pub mod auth;
pub mod feeds;
pub mod server;
pub mod social;
pub mod uploads;
pub mod videos;

pub use auth::{AuthState, Authed, Viewer};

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
    .service(
        web::resource(spec::access::ACCESS)
            .route(web::get().to(access::get))
            .route(web::put().to(access::set_mode)),
    )
    .service(
        web::resource(spec::access::ACCESS_LIST)
            // Imported lists can be long.
            .app_data(
                web::JsonConfig::default()
                    .limit(spec::access::MAX_LIST_BYTES)
                    .error_handler(|e, _| HttpError::bad_request(e.to_string()).into()),
            )
            .route(web::put().to(access::set_list)),
    )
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
    .service(web::resource(spec::uploads::FEED_UPLOADS).route(web::post().to(uploads::create)))
    .service(
        web::resource(spec::uploads::UPLOAD)
            .route(web::get().to(uploads::get))
            .route(web::delete().to(uploads::abort)),
    )
    .service(web::resource(spec::uploads::PARTS).route(web::post().to(uploads::part_urls)))
    .service(web::resource("/api/v1/uploads/{id}/parts/{number}").route(web::put().to(uploads::put_part)))
    .service(web::resource(spec::uploads::COMPLETE).route(web::post().to(uploads::complete)))
    .service(
        web::resource(spec::videos::VIDEO)
            .route(web::put().to(videos::update))
            .route(web::delete().to(videos::remove)),
    )
    .service(
        web::resource(spec::videos::VIDEO_THUMBNAIL)
            // The default body limit (256 KiB) is too small for images.
            .app_data(web::PayloadConfig::new(MAX_IMAGE_BYTES))
            .route(web::put().to(videos::set_thumbnail)),
    )
    .service(
        web::resource(spec::social::COMMENTS)
            .route(web::get().to(social::list_comments))
            .route(web::post().to(social::add_comment)),
    )
    .route(spec::social::COMMENT, web::delete().to(social::delete_comment))
    .route(spec::social::COMMENT_RATING, web::put().to(social::rate_comment))
    .service(
        web::resource(spec::social::RATING)
            .route(web::get().to(social::get_rating))
            .route(web::put().to(social::rate)),
    )
    .service(
        web::resource(spec::social::VIEWS)
            .route(web::get().to(social::get_views))
            .route(web::post().to(social::record_view)),
    );
}

#[cfg(test)]
pub(crate) mod tests;
