//! Lets pages on other sites read what a logged-out viewer can, so a video or feed can be shown on
//! any website. Only that: nothing here allows a login to be sent, so the rest of the API stays out
//! of other sites' reach.
use axum::{
    extract::Request,
    http::{
        HeaderValue, Method, StatusCode,
        header::{
            ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS,
            ACCESS_CONTROL_MAX_AGE,
        },
    },
    middleware::Next,
    response::{IntoResponse, Response},
};

const ANYONE: HeaderValue = HeaderValue::from_static("*");
/// What players use beyond what browsers always allow.
const EXPOSED: HeaderValue = HeaderValue::from_static("Accept-Ranges, Content-Range, ETag, Retry-After");

/// For routes other sites can read.
pub async fn reading(request: Request, next: Next) -> Response {
    open(&[Method::GET, Method::HEAD], HeaderValue::from_static("GET, HEAD"), request, next).await
}

/// For routes other sites can read and post to. A post can't have a login, or a body of JSON.
pub async fn reading_and_posting(request: Request, next: Next) -> Response {
    open(&[Method::GET, Method::HEAD, Method::POST], HeaderValue::from_static("GET, HEAD, POST"), request, next).await
}

async fn open(methods: &[Method], listed: HeaderValue, request: Request, next: Next) -> Response {
    if request.method() == Method::OPTIONS {
        let headers = [
            (ACCESS_CONTROL_ALLOW_ORIGIN, ANYONE),
            (ACCESS_CONTROL_ALLOW_METHODS, listed),
            (ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("Range")),
            (ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("86400")),
        ];
        return (StatusCode::NO_CONTENT, headers).into_response();
    }
    let allowed = methods.contains(request.method());
    let mut response = next.run(request).await;
    if allowed {
        // On errors as well, or a page can't tell a private feed from a host that's down.
        response.headers_mut().insert(ACCESS_CONTROL_ALLOW_ORIGIN, ANYONE);
        response.headers_mut().insert(ACCESS_CONTROL_EXPOSE_HEADERS, EXPOSED);
    }
    response
}
