//! Mounts a srv host inside an Actix Web app.
//!
//! ```no_run
//! # use actix_web::{App, HttpServer};
//! # use srv_core::host::HostConfig;
//! # use srv_server::Engine;
//! # #[actix_web::main]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine = Engine::new(HostConfig::new("https://example.com/video", "/var/lib/srv"))?;
//! engine.spawn_worker();
//! HttpServer::new(move || App::new().service(srv_actix::scope("/video", &engine)))
//!     .bind(("127.0.0.1", 8080))?
//!     .run()
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! Requests and responses are passed along as they arrive, so uploads and video aren't held in
//! memory, and a viewer going away stops whatever their request started.
use actix_web::{
    HttpRequest, HttpResponse, Scope,
    http::{StatusCode, header::{HeaderName, HeaderValue}},
    web,
};
use axum::{
    Router,
    body::Body,
    http::{Method, Request},
    response::Response,
};
use bytes::Bytes;
use futures_util::{StreamExt as _, TryStreamExt as _};
use srv_server::Engine;
use std::io;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tower::ServiceExt as _;

/// How many chunks of an upload to hold while the server catches up.
const BODY_CHANNEL_CHUNKS: usize = 4;

/// A scope at `path` serving everything `engine` does. `path` has to match the path in the host's
/// `public_url`, as that's what feeds link to and what logins are checked against.
pub fn scope(path: &str, engine: &Engine) -> Scope {
    web::scope(path).app_data(web::Data::new(engine.router())).default_service(web::to(forward))
}

/// Hands a request to the router and its response back.
async fn forward(req: HttpRequest, payload: web::Payload, router: web::Data<Router>) -> actix_web::Result<HttpResponse> {
    let request = to_request(&req, payload)?;
    // The router's a service, so it just needs calling. It never fails, as errors are responses.
    let response = router.get_ref().clone().oneshot(request).await.unwrap_or_else(|never| match never {});
    Ok(to_response(response))
}

fn to_request(req: &HttpRequest, payload: web::Payload) -> actix_web::Result<Request<Body>> {
    let path = req.match_info().unprocessed();
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    let uri = match req.query_string() {
        "" => path,
        query => format!("{path}?{query}"),
    };
    let bad = |e: &dyn std::fmt::Display| actix_web::error::ErrorBadRequest(e.to_string());
    let method = Method::from_bytes(req.method().as_str().as_bytes()).map_err(|e| bad(&e))?;
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in req.headers() {
        builder = builder.header(name.as_str(), value.as_bytes());
    }
    builder.body(body_from(payload)).map_err(|e| bad(&e))
}

/// The request's body, which Actix keeps to one thread, as a body that can go anywhere. A bounded
/// channel, so a slow server slows down the upload instead of the upload piling up in memory.
fn body_from(mut payload: web::Payload) -> Body {
    let (sender, receiver) = mpsc::channel::<Result<Bytes, io::Error>>(BODY_CHANNEL_CHUNKS);
    actix_web::rt::spawn(async move {
        while let Some(chunk) = payload.next().await {
            let chunk = chunk.map_err(|e| io::Error::other(e.to_string()));
            let stop = chunk.is_err();
            if sender.send(chunk).await.is_err() || stop {
                break;
            }
        }
    });
    Body::from_stream(ReceiverStream::new(receiver))
}

fn to_response(response: Response) -> HttpResponse {
    let (parts, body) = response.into_parts();
    let status = StatusCode::from_u16(parts.status.as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut builder = HttpResponse::build(status);
    for (name, value) in &parts.headers {
        if let (Ok(name), Ok(value)) = (HeaderName::try_from(name.as_str()), HeaderValue::from_bytes(value.as_bytes())) {
            builder.append_header((name, value));
        }
    }
    let bytes = body.into_data_stream().map_err(|e| io::Error::other(e.to_string()));
    builder.streaming(bytes)
}
