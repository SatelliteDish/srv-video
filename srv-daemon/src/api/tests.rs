//! End-to-end tests of the management API against a real app with a temp data dir.
use actix_web::{
    App,
    body::MessageBody,
    dev::{Service, ServiceResponse},
    http::{StatusCode, header},
    test, web,
};
use rsa::RsaPrivateKey;
use serde_json::{Value, json};
use srv_core::{
    account::{self, Account},
    api::{
        self as spec,
        auth::{ChallengeResponse, TokenResponse, signed_message},
    },
    host::HostConfig,
};
use std::path::Path;

use crate::{AppState, routes};

struct Fixture {
    _dir: tempfile::TempDir,
    data_dir: std::path::PathBuf,
    admin: Account,
    bob: Account,
    state: web::Data<AppState>,
}

fn account() -> Account {
    Account::from_key(RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap())
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (admin, bob) = (account(), account());
    let config = HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        public_url: "https://videos.example".into(),
        admins: vec![admin.fingerprint()],
        ..Default::default()
    };
    let log = slog::Logger::root(slog::Discard, slog::o!());
    let state = web::Data::new(AppState::new(config, log).unwrap());
    Fixture { data_dir: dir.path().to_path_buf(), _dir: dir, admin, bob, state }
}

macro_rules! app {
    ($f:expr) => {
        test::init_service(App::new().app_data($f.state.clone()).configure(routes)).await
    };
}

async fn json_of(res: ServiceResponse<impl MessageBody>) -> Value {
    let body = test::read_body(res).await;
    serde_json::from_slice(&body).unwrap_or(Value::Null)
}

/// Runs the login flow, signing for `audience`. Returns the token response or the status.
async fn login_for<S, B>(app: &S, who: &Account, audience: &str) -> Result<TokenResponse, StatusCode>
where
    S: Service<actix_http::Request, Response = ServiceResponse<B>, Error = actix_web::Error>,
    B: MessageBody,
{
    let public_key = account::public_key_to_pem(&who.public_key());
    let req = test::TestRequest::post().uri(spec::auth::CHALLENGE).set_json(json!({ "public_key": public_key })).to_request();
    let challenge: ChallengeResponse = test::call_and_read_body_json(app, req).await;

    let signature = who.sign(signed_message(audience, &challenge.nonce).as_bytes());
    let req = test::TestRequest::post()
        .uri(spec::auth::TOKEN)
        .set_json(json!({ "public_key": public_key, "nonce": challenge.nonce, "audience": audience, "signature": signature }))
        .to_request();
    let res = test::call_service(app, req).await;
    match res.status() {
        StatusCode::OK => Ok(test::read_body_json(res).await),
        status => Err(status),
    }
}

async fn login<S, B>(app: &S, who: &Account) -> String
where
    S: Service<actix_http::Request, Response = ServiceResponse<B>, Error = actix_web::Error>,
    B: MessageBody,
{
    login_for(app, who, "videos.example").await.unwrap().token
}

fn authed(req: test::TestRequest, token: &str) -> actix_http::Request {
    req.insert_header((header::AUTHORIZATION, format!("Bearer {token}"))).to_request()
}

#[actix_web::test]
async fn health_needs_no_login() {
    let f = fixture();
    let app = app!(f);
    let res = test::call_service(&app, test::TestRequest::get().uri(spec::server::HEALTH).to_request()).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(json_of(res).await["version"].is_string());
}

#[actix_web::test]
async fn login_and_admin_checks() {
    let f = fixture();
    let app = app!(f);

    let admin = login_for(&app, &f.admin, "videos.example").await.unwrap();
    assert!(admin.is_admin);
    assert_eq!(admin.fingerprint, f.admin.fingerprint());
    // Loopback on the configured port also works, for clients on the same machine.
    assert!(login_for(&app, &f.admin, "127.0.0.1:8080").await.is_ok());

    let res = test::call_service(&app, authed(test::TestRequest::get().uri(spec::server::STATUS), &admin.token)).await;
    assert_eq!(res.status(), StatusCode::OK);

    let bob = login(&app, &f.bob).await;
    let res = test::call_service(&app, authed(test::TestRequest::get().uri(spec::server::STATUS), &bob)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let res = test::call_service(&app, authed(test::TestRequest::post().uri(spec::server::SHUTDOWN), &bob)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = test::call_service(&app, test::TestRequest::get().uri(spec::server::STATUS).to_request()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let res = test::call_service(&app, authed(test::TestRequest::get().uri(spec::server::STATUS), "forged.token.here")).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[actix_web::test]
async fn bad_logins_are_rejected() {
    let f = fixture();
    let app = app!(f);
    // Signed for another host: a relayed login.
    assert_eq!(login_for(&app, &f.admin, "evil.example").await.unwrap_err(), StatusCode::UNAUTHORIZED);
    // Loopback on a different port is a different host.
    assert_eq!(login_for(&app, &f.admin, "127.0.0.1:9999").await.unwrap_err(), StatusCode::UNAUTHORIZED);

    // A nonce can't be reused, and must be signed by the key it was issued to.
    let public_key = account::public_key_to_pem(&f.admin.public_key());
    let req = test::TestRequest::post().uri(spec::auth::CHALLENGE).set_json(json!({ "public_key": public_key })).to_request();
    let challenge: ChallengeResponse = test::call_and_read_body_json(&app, req).await;
    let token_req = |signer: &Account| {
        test::TestRequest::post()
            .uri(spec::auth::TOKEN)
            .set_json(json!({
                "public_key": public_key,
                "nonce": challenge.nonce,
                "audience": "videos.example",
                "signature": signer.sign(signed_message("videos.example", &challenge.nonce).as_bytes()),
            }))
            .to_request()
    };
    assert_eq!(test::call_service(&app, token_req(&f.bob)).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(test::call_service(&app, token_req(&f.admin)).await.status(), StatusCode::UNAUTHORIZED); // used up
}

async fn create_feed<S, B>(app: &S, token: &str, owner: &Account, slug: &str) -> StatusCode
where
    S: Service<actix_http::Request, Response = ServiceResponse<B>, Error = actix_web::Error>,
    B: MessageBody,
{
    let body = json!({
        "slug": slug,
        "owner_key": account::public_key_to_pem(&owner.public_key()),
        "title": slug, "link": "", "description": "",
    });
    test::call_service(app, authed(test::TestRequest::post().uri(spec::feeds::FEEDS).set_json(body), token)).await.status()
}

#[actix_web::test]
async fn feed_ownership() {
    let f = fixture();
    let app = app!(f);
    let (admin, bob) = (login(&app, &f.admin).await, login(&app, &f.bob).await);

    assert_eq!(create_feed(&app, &admin, &f.admin, "cats").await, StatusCode::OK);
    assert_eq!(create_feed(&app, &admin, &f.admin, "cats").await, StatusCode::CONFLICT);
    assert_eq!(create_feed(&app, &admin, &f.bob, "theirs").await, StatusCode::FORBIDDEN); // not your key
    assert_eq!(create_feed(&app, &bob, &f.bob, "mine").await, StatusCode::FORBIDDEN); // not an admin

    let feeds = |token: &str| authed(test::TestRequest::get().uri(spec::feeds::FEEDS), token);
    assert_eq!(json_of(test::call_service(&app, feeds(&admin)).await).await.as_array().unwrap().len(), 1);
    assert_eq!(json_of(test::call_service(&app, feeds(&bob)).await).await, json!([]));

    let cats = spec::path(spec::feeds::FEED, "{slug}", "cats");
    let update = |token: &str| {
        authed(test::TestRequest::put().uri(&cats).set_json(json!({ "title": "Cats!", "link": "", "description": "" })), token)
    };
    assert_eq!(test::call_service(&app, update(&bob)).await.status(), StatusCode::FORBIDDEN);
    let res = test::call_service(&app, update(&admin)).await;
    assert_eq!(json_of(res).await["title"], "Cats!");

    let missing = spec::path(spec::feeds::FEED, "{slug}", "nope");
    let res = test::call_service(&app, authed(test::TestRequest::get().uri(&missing), &admin)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[actix_web::test]
async fn feed_images() {
    let f = fixture();
    let app = app!(f);
    let (admin, bob) = (login(&app, &f.admin).await, login(&app, &f.bob).await);
    assert_eq!(create_feed(&app, &admin, &f.admin, "cats").await, StatusCode::OK);
    let uri = spec::path(spec::feeds::FEED_IMAGE, "{slug}", "cats");
    let png = b"\x89PNG\r\n\x1a\nimage-bytes".as_slice();
    let put = |token: &str, body: &'static [u8]| authed(test::TestRequest::put().uri(&uri).set_payload(body), token);

    assert_eq!(test::call_service(&app, put(&bob, png)).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(test::call_service(&app, put(&admin, b"not an image")).await.status(), StatusCode::BAD_REQUEST);
    let res = test::call_service(&app, put(&admin, png)).await;
    assert_eq!(json_of(res).await["has_image_file"], true);

    // Served publicly, and linked from the feed.
    let res = test::call_service(&app, test::TestRequest::get().uri("/feeds/cats/image").to_request()).await;
    assert_eq!(res.headers().get(header::CONTENT_TYPE).unwrap(), "image/png");
    assert_eq!(test::read_body(res).await.as_ref(), png);
    let req = test::TestRequest::get().uri("/feeds/cats.xml").to_request();
    let xml = String::from_utf8(test::call_and_read_body(&app, req).await.to_vec()).unwrap();
    assert!(xml.contains("https://videos.example/feeds/cats/image"), "{xml}");

    let res = test::call_service(&app, authed(test::TestRequest::delete().uri(&uri), &admin)).await;
    assert_eq!(json_of(res).await["has_image_file"], false);
    let res = test::call_service(&app, test::TestRequest::get().uri("/feeds/cats/image").to_request()).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// A multipart body with the given `(name, bytes)` parts.
fn multipart(parts: &[(&str, &[u8])]) -> (String, Vec<u8>) {
    const BOUNDARY: &str = "srvtestboundary";
    let mut body = Vec::new();
    for (name, bytes) in parts {
        body.extend_from_slice(
            format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

fn mp4() -> Vec<u8> {
    let mut bytes = b"\0\0\0\x18ftypisom\0\0\0\0".to_vec();
    bytes.resize(4000, 9);
    bytes
}

fn files_under(dir: &Path, sub: &str) -> usize {
    fn count(dir: &Path) -> usize {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { count(&e.path()) } else { 1 }).sum()
    }
    count(&dir.join(sub))
}

#[actix_web::test]
async fn upload_list_edit_delete() {
    let f = fixture();
    let app = app!(f);
    let (admin, bob) = (login(&app, &f.admin).await, login(&app, &f.bob).await);
    assert_eq!(create_feed(&app, &admin, &f.admin, "cats").await, StatusCode::OK);
    let uri = spec::path(spec::videos::FEED_VIDEOS, "{slug}", "cats");
    let upload = |token: &str, parts: &[(&str, &[u8])]| {
        let (content_type, body) = multipart(parts);
        authed(test::TestRequest::post().uri(&uri).insert_header((header::CONTENT_TYPE, content_type)).set_payload(body), token)
    };
    let meta = br#"{"title":"Kitten","thumbnail":null,"description":"so small","tags":["cat"],"references":{},"related":[]}"#;
    let video = mp4();
    let png = b"\x89PNG\r\n\x1a\nimage-bytes".as_slice();

    // Not the owner.
    let res = test::call_service(&app, upload(&bob, &[("meta", meta), ("video", &video)])).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    // Not a video: rejected, and nothing is left on disk.
    let res = test::call_service(&app, upload(&admin, &[("meta", meta), ("video", &[b'x'; 500])])).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(files_under(&f.data_dir, "videos"), 0);
    // Parts out of order.
    let res = test::call_service(&app, upload(&admin, &[("video", &video), ("meta", meta)])).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = test::call_service(&app, upload(&admin, &[("meta", meta), ("thumbnail", png), ("video", &video)])).await;
    assert_eq!(res.status(), StatusCode::OK);
    let info = json_of(res).await;
    let id = info["id"].as_str().unwrap().to_string();
    assert_eq!((info["size"].as_u64(), info["has_thumbnail"].as_bool()), (Some(4000), Some(true)));

    // It's in the public feed, with working stream and thumbnail URLs.
    let req = test::TestRequest::get().uri(&srv_core::protocol::FEED_ROUTE.replace("{slug}", "cats")).to_request();
    let xml = String::from_utf8(test::call_and_read_body(&app, req).await.to_vec()).unwrap();
    assert!(xml.contains(&format!(r#"<guid isPermaLink="false">{id}</guid>"#)), "{xml}");
    assert!(xml.contains(&format!("https://videos.example/thumbnail/{id}")));
    let req = test::TestRequest::get().uri(&format!("/stream/{id}")).to_request();
    assert_eq!(test::call_and_read_body(&app, req).await.as_ref(), video.as_slice());

    let list = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&uri), &admin)).await).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    let video_uri = spec::path(spec::videos::VIDEO, "{id}", &id);
    let edit = |token: &str| {
        authed(test::TestRequest::put().uri(&video_uri).set_json(json!({ "title": "Cat", "tags": [], "references": {}, "related": [] })), token)
    };
    assert_eq!(test::call_service(&app, edit(&bob)).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_of(test::call_service(&app, edit(&admin)).await).await["meta"]["title"], "Cat");

    let res = test::call_service(&app, authed(test::TestRequest::delete().uri(&video_uri), &bob)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let res = test::call_service(&app, authed(test::TestRequest::delete().uri(&video_uri), &admin)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(files_under(&f.data_dir, "videos") + files_under(&f.data_dir, "thumbnails"), 0);
}
