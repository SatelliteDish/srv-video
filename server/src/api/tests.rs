//! End-to-end tests of the management API against a real app with a temp data dir.
use axum::{
    Router,
    http::{StatusCode, header},
    response::Response,
};
use rsa::RsaPrivateKey;
use serde_json::{Value, json};
use srv_core::{
    account::{self, Account},
    api::{
        self as spec,
        auth::{ChallengeResponse, TokenResponse, signed_message},
    },
    host::{
        HostConfig,
        config::TranscodeConfig,
        transcode,
    },
};
use std::path::Path;

use crate::Engine;

type App = Router;
type ServiceResponse = Response;

/// Sends requests straight to a router.
mod test {
    use axum::{
        Router,
        body::{Body, Bytes},
        http::{HeaderName, HeaderValue, Method, Request},
        response::Response,
    };
    use http_body_util::BodyExt as _;
    use serde::{Serialize, de::DeserializeOwned};
    use tower::ServiceExt as _;

    pub struct TestRequest {
        method: Method,
        uri: String,
        headers: Vec<(HeaderName, HeaderValue)>,
        body: Vec<u8>,
    }

    impl TestRequest {
        fn new(method: Method) -> Self {
            Self { method, uri: String::new(), headers: Vec::new(), body: Vec::new() }
        }

        pub fn get() -> Self {
            Self::new(Method::GET)
        }

        pub fn post() -> Self {
            Self::new(Method::POST)
        }

        pub fn put() -> Self {
            Self::new(Method::PUT)
        }

        pub fn delete() -> Self {
            Self::new(Method::DELETE)
        }

        pub fn uri(mut self, uri: &str) -> Self {
            self.uri = uri.to_string();
            self
        }

        pub fn set_json(self, body: impl Serialize) -> Self {
            let body = serde_json::to_vec(&body).unwrap();
            self.insert_header((axum::http::header::CONTENT_TYPE, "application/json")).set_payload(body)
        }

        pub fn set_payload(mut self, body: impl AsRef<[u8]>) -> Self {
            self.body = body.as_ref().to_vec();
            self
        }

        pub fn insert_header(mut self, (name, value): (HeaderName, impl AsRef<str>)) -> Self {
            self.headers.push((name, HeaderValue::from_str(value.as_ref()).unwrap()));
            self
        }

        #[allow(clippy::wrong_self_convention)]
        pub fn to_request(self) -> Request<Body> {
            let mut request = Request::builder().method(self.method).uri(self.uri);
            for (name, value) in self.headers {
                request = request.header(name, value);
            }
            request.body(Body::from(self.body)).unwrap()
        }
    }

    pub async fn call_service(app: &Router, request: Request<Body>) -> Response {
        app.clone().oneshot(request).await.unwrap()
    }

    pub async fn read_body(response: Response) -> Bytes {
        response.into_body().collect().await.unwrap().to_bytes()
    }

    pub async fn read_body_json<T: DeserializeOwned>(response: Response) -> T {
        serde_json::from_slice(&read_body(response).await).unwrap()
    }

    pub async fn call_and_read_body(app: &Router, request: Request<Body>) -> Bytes {
        read_body(call_service(app, request).await).await
    }

    pub async fn call_and_read_body_json<T: DeserializeOwned>(app: &Router, request: Request<Body>) -> T {
        read_body_json(call_service(app, request).await).await
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    data_dir: std::path::PathBuf,
    admin: Account,
    bob: Account,
    state: Engine,
}

fn account() -> Account {
    Account::from_key(RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap())
}

fn fixture() -> Fixture {
    // Most tests upload fake videos, which ffmpeg would rightly refuse.
    fixture_with(TranscodeConfig { enabled: false, ..Default::default() })
}

fn fixture_with(transcode: TranscodeConfig) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (admin, bob) = (account(), account());
    let config = HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        public_url: "https://videos.example".into(),
        admins: vec![admin.fingerprint()],
        transcode,
        ..Default::default()
    };
    let state = Engine::standalone(config, Default::default()).unwrap();
    Fixture { data_dir: dir.path().to_path_buf(), _dir: dir, admin, bob, state }
}

macro_rules! app {
    ($f:expr) => {
        $f.state.router()
    };
}

async fn json_of(res: ServiceResponse) -> Value {
    let body = test::read_body(res).await;
    serde_json::from_slice(&body).unwrap_or(Value::Null)
}

/// Runs the login flow, signing for `audience`. Returns the token response or the status.
async fn login_for(app: &App, who: &Account, audience: &str) -> Result<TokenResponse, StatusCode> {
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

async fn login(app: &App, who: &Account) -> String {
    login_for(app, who, "videos.example").await.unwrap().token
}

fn authed(req: test::TestRequest, token: &str) -> axum::http::Request<axum::body::Body> {
    req.insert_header((header::AUTHORIZATION, format!("Bearer {token}"))).to_request()
}

#[tokio::test]
async fn health_is_for_admins() {
    let f = fixture();
    let app = app!(f);
    let health = || test::TestRequest::get().uri(spec::server::HEALTH);
    // This is also how tools on the same machine tell that a server is running.
    let res = test::call_service(&app, health().to_request()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(res).await, json!({ "error": "log in first" }));

    let bob = login(&app, &account()).await;
    assert_eq!(test::call_service(&app, authed(health(), &bob)).await.status(), StatusCode::FORBIDDEN);
    let admin = login(&app, &f.admin).await;
    let health = json_of(test::call_service(&app, authed(health(), &admin)).await).await;
    assert!(health["version"].is_string());
    assert_eq!(health["build"], srv_core::BUILD_ID);
}

#[tokio::test]
async fn login_and_admin_checks() {
    let f = fixture();
    let app = app!(f);

    let admin = login_for(&app, &f.admin, "videos.example").await.unwrap();
    assert!(admin.is_admin);
    assert_eq!(admin.fingerprint, f.admin.fingerprint());
    // Not for loopback, which any other host could be sent a signature for.
    for loopback in ["127.0.0.1:8080", "localhost:8080", "[::1]:8080"] {
        assert_eq!(login_for(&app, &f.admin, loopback).await.unwrap_err(), StatusCode::UNAUTHORIZED);
    }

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

#[tokio::test]
async fn bad_logins_are_rejected() {
    let f = fixture();
    let app = app!(f);
    // Signed for another host: a relayed login.
    assert_eq!(login_for(&app, &f.admin, "evil.example").await.unwrap_err(), StatusCode::UNAUTHORIZED);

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

async fn create_feed(app: &App, token: &str, owner: &Account, slug: &str) -> StatusCode {
    let body = json!({
        "slug": slug,
        "owner_key": account::public_key_to_pem(&owner.public_key()),
        "title": slug, "link": "", "description": "",
    });
    test::call_service(app, authed(test::TestRequest::post().uri(spec::feeds::FEEDS).set_json(body), token)).await.status()
}

#[tokio::test]
async fn hosts_inside_other_programs_only_answer_to_their_public_url() {
    let f = fixture();
    let inside = Engine::new(f.state.config.clone()).unwrap().router();
    assert!(login_for(&inside, &f.admin, "videos.example").await.is_ok());
    // What's signed for some other server on this machine isn't for this one.
    assert_eq!(login_for(&inside, &f.admin, "127.0.0.1:8080").await.unwrap_err(), StatusCode::UNAUTHORIZED);
    // Nor can it be stopped: it's not its to stop.
    let admin = login(&inside, &f.admin).await;
    let res = test::call_service(&inside, authed(test::TestRequest::post().uri(spec::server::SHUTDOWN), &admin)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let health = json_of(test::call_service(&inside, authed(test::TestRequest::get().uri(spec::server::HEALTH), &admin)).await).await;
    assert_eq!(health["features"]["server_control"], false);
}

#[tokio::test]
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

#[tokio::test]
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

#[tokio::test]
async fn setting_a_thumbnail_after_uploading() {
    let f = fixture();
    let app = app!(f);
    let (admin, bob) = (login(&app, &f.admin).await, login(&app, &f.bob).await);
    assert_eq!(create_feed(&app, &admin, &f.admin, "cats").await, StatusCode::OK);
    let meta = br#"{"title":"Kitten","thumbnail":null,"description":"","tags":[],"references":{},"related":[]}"#;
    let info = json_of(upload_file(&app, &admin, "cats", meta, &mp4()).await).await;
    assert_eq!(info["has_thumbnail"], false);
    let id = info["id"].as_str().unwrap().to_string();

    let uri = spec::path(spec::videos::VIDEO_THUMBNAIL, "{id}", &id);
    let png = b"\x89PNG\r\n\x1a\nimage-bytes".as_slice();
    let put = |token: &str, body: Vec<u8>| authed(test::TestRequest::put().uri(&uri).set_payload(body), token);

    let res = test::call_service(&app, test::TestRequest::put().uri(&uri).set_payload(png).to_request()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(test::call_service(&app, put(&bob, png.to_vec())).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(test::call_service(&app, put(&admin, b"not an image".to_vec())).await.status(), StatusCode::BAD_REQUEST);
    // Bigger than an image may be, and bigger than the default body limit.
    let huge = [png, &vec![0; srv_core::protocol::MAX_IMAGE_BYTES + 1]].concat();
    assert!(test::call_service(&app, put(&admin, huge)).await.status().is_client_error());
    let missing = spec::path(spec::videos::VIDEO_THUMBNAIL, "{id}", "nope");
    let req = authed(test::TestRequest::put().uri(&missing).set_payload(png), &admin);
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::NOT_FOUND);

    // Over the default 256 KiB limit, under the image limit.
    let large = [png, &vec![0; 512 * 1024]].concat();
    let res = test::call_service(&app, put(&admin, large.clone())).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_of(res).await["has_thumbnail"], true);
    let res = test::call_service(&app, test::TestRequest::get().uri(&format!("/thumbnail/{id}")).to_request()).await;
    assert_eq!(res.headers().get(header::CONTENT_TYPE).unwrap(), "image/png");
    assert_eq!(test::read_body(res).await.as_ref(), large.as_slice());
}

/// Uploads `video` in parts, returning the first response that fails, or else the finished video.
async fn upload_file(app: &App, token: &str, slug: &str, meta: &[u8], video: &[u8]) -> ServiceResponse {
    let body = json!({ "meta": serde_json::from_slice::<Value>(meta).unwrap(), "size": video.len() });
    let create = spec::path(spec::uploads::FEED_UPLOADS, "{slug}", slug);
    let res = test::call_service(app, authed(test::TestRequest::post().uri(&create).set_json(body), token)).await;
    if res.status() != StatusCode::OK {
        return res;
    }
    let session: srv_core::api::uploads::UploadSession = test::read_body_json(res).await;

    let urls = spec::path(spec::uploads::PARTS, "{id}", &session.id);
    let mut parts = Vec::new();
    for number in 1..=session.part_count {
        let req = authed(test::TestRequest::post().uri(&urls).set_json(json!({ "numbers": [number] })), token);
        let url: srv_core::api::uploads::PartUrls = test::call_and_read_body_json(app, req).await;
        let start = (number - 1) as usize * session.part_size as usize;
        let bytes = video[start..(start + session.part_size as usize).min(video.len())].to_vec();
        let req = test::TestRequest::put().uri(&url.parts[0].url).set_payload(bytes).to_request();
        let res = test::call_service(app, req).await;
        assert_eq!(res.status(), StatusCode::OK);
        parts.push(json!({ "number": number, "etag": res.headers().get(header::ETAG).unwrap().to_str().unwrap() }));
    }
    let complete = spec::path(spec::uploads::COMPLETE, "{id}", &session.id);
    test::call_service(app, authed(test::TestRequest::post().uri(&complete).set_json(json!({ "parts": parts })), token)).await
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

#[tokio::test]
async fn upload_list_edit_delete() {
    let f = fixture();
    let app = app!(f);
    let (admin, bob) = (login(&app, &f.admin).await, login(&app, &f.bob).await);
    assert_eq!(create_feed(&app, &admin, &f.admin, "cats").await, StatusCode::OK);
    let uri = spec::path(spec::videos::FEED_VIDEOS, "{slug}", "cats");
    let meta = br#"{"title":"Kitten","thumbnail":null,"description":"so small","tags":["cat"],"references":{},"related":[]}"#;
    let video = mp4();
    let png = b"\x89PNG\r\n\x1a\nimage-bytes".as_slice();

    // Not the owner.
    assert_eq!(upload_file(&app, &bob, "cats", meta, &video).await.status(), StatusCode::FORBIDDEN);
    // Not a video: refused, and it doesn't become one.
    assert_eq!(upload_file(&app, &admin, "cats", meta, &[b'x'; 500]).await.status(), StatusCode::BAD_REQUEST);
    assert_eq!(files_under(&f.data_dir, "videos") - files_under(&f.data_dir, "videos/.staging"), 0);

    let res = upload_file(&app, &admin, "cats", meta, &video).await;
    assert_eq!(res.status(), StatusCode::OK);
    let info = json_of(res).await;
    let id = info["id"].as_str().unwrap().to_string();
    assert_eq!(info["size"].as_u64(), Some(4000));
    let thumbnail_uri = spec::path(spec::videos::VIDEO_THUMBNAIL, "{id}", &id);
    let req = authed(test::TestRequest::put().uri(&thumbnail_uri).set_payload(png), &admin);
    assert_eq!(json_of(test::call_service(&app, req).await).await["has_thumbnail"], true);

    // Uploads nobody finishes get cleared away, once they've expired.
    let abandoned = spec::path(spec::uploads::FEED_UPLOADS, "{slug}", "cats");
    let body = json!({ "meta": serde_json::from_slice::<Value>(meta).unwrap(), "size": 10 });
    let req = authed(test::TestRequest::post().uri(&abandoned).set_json(body), &admin);
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::OK);

    // It's in the public feed, with working stream and thumbnail URLs.
    let req = test::TestRequest::get().uri(&srv_core::protocol::FEED_ROUTE.replace("{slug}", "cats")).to_request();
    let xml = String::from_utf8(test::call_and_read_body(&app, req).await.to_vec()).unwrap();
    assert!(xml.contains(&format!(r#"<guid isPermaLink="false">{id}</guid>"#)), "{xml}");
    assert!(xml.contains(&format!("https://videos.example/thumbnail/{id}")));
    let req = test::TestRequest::get().uri(&format!("/stream/{id}")).to_request();
    assert_eq!(test::call_and_read_body(&app, req).await.as_ref(), video.as_slice());

    let list = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&uri), &admin)).await).await["videos"].clone();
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
    assert_eq!(files_under(&f.data_dir, "videos") - files_under(&f.data_dir, "videos/.staging"), 0);
    assert_eq!(files_under(&f.data_dir, "thumbnails"), 0);
}

/// Creates feed "cats" owned by the admin with one video in it. Returns the video id.
async fn video_fixture(app: &App, f: &Fixture) -> String {
    let admin = login(app, &f.admin).await;
    assert_eq!(create_feed(app, &admin, &f.admin, "cats").await, StatusCode::OK);
    let meta = br#"{"title":"Kitten","thumbnail":null,"description":null,"tags":[],"references":{},"related":[]}"#;
    let res = upload_file(app, &admin, "cats", meta, &mp4()).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_of(res).await["id"].as_str().unwrap().to_string()
}

fn named(name: &str) -> Account {
    let mut account = account();
    account.username = Some(name.into());
    account
}

#[tokio::test]
async fn comments_are_signed_and_follow_renames() {
    use srv_core::api::social::NewComment;
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let uri = spec::path(spec::social::COMMENTS, "{id}", &id);
    let post = |token: &str, comment: &NewComment| authed(test::TestRequest::post().uri(&uri).set_json(comment), token);

    let mut alice = named("Alice");
    let token = login(&app, &alice).await;
    let first = NewComment::sign(&alice, "videos.example", &id, "hello");

    // Logging in is required, as the key that signed it.
    let res = test::call_service(&app, test::TestRequest::post().uri(&uri).set_json(&first).to_request()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let bob = login(&app, &f.bob).await;
    assert_eq!(test::call_service(&app, post(&bob, &first)).await.status(), StatusCode::FORBIDDEN);
    // Altered after signing.
    let tampered = NewComment { body: "goodbye".into(), ..first.clone() };
    assert_eq!(test::call_service(&app, post(&token, &tampered)).await.status(), StatusCode::BAD_REQUEST);
    // Signed for another host.
    let elsewhere = NewComment::sign(&alice, "evil.example", &id, "hello");
    assert_eq!(test::call_service(&app, post(&token, &elsewhere)).await.status(), StatusCode::BAD_REQUEST);

    assert_eq!(test::call_service(&app, post(&token, &first)).await.status(), StatusCode::OK);
    assert_eq!(test::call_service(&app, post(&token, &first)).await.status(), StatusCode::CONFLICT); // replayed
    alice.username = Some("Alicia".into());
    let second = NewComment::sign(&alice, "videos.example", &id, "renamed");
    assert_eq!(test::call_service(&app, post(&token, &second)).await.status(), StatusCode::OK);

    // Public, and every comment shows the latest name.
    let list = json_of(test::call_service(&app, test::TestRequest::get().uri(&uri).to_request()).await).await;
    let names: Vec<_> = list.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Alicia", "Alicia"]);
    let comments: Vec<srv_core::api::social::Comment> = serde_json::from_value(list).unwrap();
    assert!(comments.iter().all(|c| c.verify()));

    // Only the author or the feed's owner can delete.
    let delete = |token: &str, cid: &str| authed(test::TestRequest::delete().uri(&spec::path(spec::social::COMMENT, "{cid}", cid)), token);
    assert_eq!(test::call_service(&app, delete(&bob, &comments[0].id)).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(test::call_service(&app, delete(&token, &comments[0].id)).await.status(), StatusCode::NO_CONTENT);
    let owner = login(&app, &f.admin).await;
    assert_eq!(test::call_service(&app, delete(&owner, &comments[1].id)).await.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn ratings_are_one_per_account() {
    use srv_core::api::social::{RateRequest, Rated, Vote};
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let uri = spec::path(spec::social::RATING, "{id}", &id);
    let alice = account();
    let token = login(&app, &alice).await;
    let rate = |vote| {
        std::thread::sleep(std::time::Duration::from_millis(2));
        authed(test::TestRequest::put().uri(&uri).set_json(RateRequest::sign(&alice, "videos.example", Rated::Video(&id), vote)), &token)
    };

    let res = json_of(test::call_service(&app, rate(Some(Vote::Like))).await).await;
    assert_eq!(res, json!({ "likes": 1, "dislikes": 0, "mine": "like" }));
    let res = json_of(test::call_service(&app, rate(Some(Vote::Like))).await).await;
    assert_eq!(res["likes"], 1);
    let res = json_of(test::call_service(&app, rate(Some(Vote::Dislike))).await).await;
    assert_eq!(res, json!({ "likes": 0, "dislikes": 1, "mine": "dislike" }));

    // Anyone sees the counts; only you see yours.
    let public = json_of(test::call_service(&app, test::TestRequest::get().uri(&uri).to_request()).await).await;
    assert_eq!(public, json!({ "likes": 0, "dislikes": 1, "mine": null }));
    let mine = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&uri), &token)).await).await;
    assert_eq!(mine["mine"], "dislike");
    let bob = login(&app, &f.bob).await;
    let theirs = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&uri), &bob)).await).await;
    assert_eq!(theirs["mine"], Value::Null);

    // Someone else's signed rating can't be submitted under your login.
    let req = authed(test::TestRequest::put().uri(&uri).set_json(RateRequest::sign(&alice, "videos.example", Rated::Video(&id), None)), &bob);
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::FORBIDDEN);

    let res = json_of(test::call_service(&app, rate(None)).await).await;
    assert_eq!(res, json!({ "likes": 0, "dislikes": 0, "mine": null }));
}

#[tokio::test]
async fn views_and_feed_links() {
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let uri = spec::path(spec::social::VIEWS, "{id}", &id);
    for expected in 1..=3 {
        let res = json_of(test::call_service(&app, test::TestRequest::post().uri(&uri).to_request()).await).await;
        assert_eq!(res["views"], expected);
    }
    let res = json_of(test::call_service(&app, test::TestRequest::get().uri(&uri).to_request()).await).await;
    assert_eq!(res["views"], 3);
    let missing = spec::path(spec::social::VIEWS, "{id}", "nope");
    let res = test::call_service(&app, test::TestRequest::post().uri(&missing).to_request()).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let xml = String::from_utf8(test::call_and_read_body(&app, test::TestRequest::get().uri("/feeds/cats.xml").to_request()).await.to_vec()).unwrap();
    for route in [spec::social::COMMENTS, spec::social::RATING, spec::social::VIEWS] {
        let url = format!("https://videos.example{}", spec::path(route, "{id}", &id));
        assert!(xml.contains(&url), "{url} in {xml}");
    }
}

#[tokio::test]
async fn comments_can_be_rated() {
    use srv_core::api::social::{Comment, NewComment, RateRequest, Rated, Vote};
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let comments_uri = spec::path(spec::social::COMMENTS, "{id}", &id);

    let alice = named("Alice");
    let alice_token = login(&app, &alice).await;
    let req = authed(test::TestRequest::post().uri(&comments_uri).set_json(NewComment::sign(&alice, "videos.example", &id, "hi")), &alice_token);
    let comment: Comment = test::call_and_read_body_json(&app, req).await;

    let bob = account();
    let bob_token = login(&app, &bob).await;
    let uri = spec::path(spec::social::COMMENT_RATING, "{cid}", &comment.id);
    let rate = |who: &Account, token: &str, target: Rated, vote| {
        std::thread::sleep(std::time::Duration::from_millis(2));
        authed(test::TestRequest::put().uri(&uri).set_json(RateRequest::sign(who, "videos.example", target, vote)), token)
    };

    let res = json_of(test::call_service(&app, rate(&bob, &bob_token, Rated::Comment(&comment.id), Some(Vote::Like))).await).await;
    assert_eq!(res, json!({ "likes": 1, "dislikes": 0, "mine": "like" }));
    let res = json_of(test::call_service(&app, rate(&bob, &bob_token, Rated::Comment(&comment.id), Some(Vote::Dislike))).await).await;
    assert_eq!(res, json!({ "likes": 0, "dislikes": 1, "mine": "dislike" }));
    // A video rating can't be used on a comment, and you can't submit someone else's.
    let res = test::call_service(&app, rate(&bob, &bob_token, Rated::Video(&comment.id), Some(Vote::Like))).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = test::call_service(&app, rate(&bob, &alice_token, Rated::Comment(&comment.id), Some(Vote::Like))).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Everyone sees the counts in the list; only Bob sees his choice.
    let public = json_of(test::call_service(&app, test::TestRequest::get().uri(&comments_uri).to_request()).await).await;
    assert_eq!(public[0]["rating"], json!({ "likes": 0, "dislikes": 1, "mine": null }));
    let mine = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&comments_uri), &bob_token)).await).await;
    assert_eq!(mine[0]["rating"]["mine"], "dislike");
    let theirs = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&comments_uri), &alice_token)).await).await;
    assert_eq!(theirs[0]["rating"]["mine"], Value::Null);
}

#[tokio::test]
async fn replies() {
    use srv_core::api::social::{Comment, NewComment};
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let uri = spec::path(spec::social::COMMENTS, "{id}", &id);
    let alice = named("Alice");
    let token = login(&app, &alice).await;
    let post = |c: NewComment| authed(test::TestRequest::post().uri(&uri).set_json(c), &token);

    let top: Comment = test::call_and_read_body_json(&app, post(NewComment::sign(&alice, "videos.example", &id, "top"))).await;
    let reply: Comment =
        test::call_and_read_body_json(&app, post(NewComment::sign_reply(&alice, "videos.example", &id, Some(&top.id), "reply"))).await;
    assert_eq!(reply.parent.as_deref(), Some(top.id.as_str()));
    let deeper = NewComment::sign_reply(&alice, "videos.example", &id, Some(&reply.id), "deeper");
    assert_eq!(test::call_service(&app, post(deeper)).await.status(), StatusCode::BAD_REQUEST);
    let list = json_of(test::call_service(&app, test::TestRequest::get().uri(&uri).to_request()).await).await;
    let bodies: Vec<_> = list.as_array().unwrap().iter().map(|c| c["body"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["top", "reply"]);
}

/// Sets the feed's access mode as `token`'s account. Returns the status.
async fn set_access(app: &App, token: &str, slug: &str, mode: &str) -> StatusCode {
    let uri = spec::path(spec::access::ACCESS, "{slug}", slug);
    test::call_service(app, authed(test::TestRequest::put().uri(&uri).set_json(json!({ "access": mode })), token)).await.status()
}

/// Replaces a list as `token`'s account. Returns the status.
async fn set_list(app: &App, token: &str, slug: &str, kind: &str, who: &[&Account]) -> StatusCode {
    let uri = spec::path(spec::access::ACCESS_LIST, "{slug}", slug).replace("{kind}", kind);
    let entries: Vec<_> = who.iter().map(|a| json!({ "fingerprint": a.fingerprint(), "note": "test" })).collect();
    test::call_service(app, authed(test::TestRequest::put().uri(&uri).set_json(entries), token)).await.status()
}

#[tokio::test]
async fn blocked_accounts_cant_interact_and_are_hidden() {
    use srv_core::api::social::{NewComment, RateRequest, Rated, Vote};
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let owner = login(&app, &f.admin).await;
    let comments = spec::path(spec::social::COMMENTS, "{id}", &id);
    let alice = named("Alice");
    let token = login(&app, &alice).await;
    let post = |body: &str| authed(test::TestRequest::post().uri(&comments).set_json(NewComment::sign(&alice, "videos.example", &id, body)), &token);
    assert_eq!(test::call_service(&app, post("before")).await.status(), StatusCode::OK);

    // Only the owner (or an admin) manages lists.
    let bob = login(&app, &f.bob).await;
    assert_eq!(set_list(&app, &bob, "cats", "block", &[&alice]).await, StatusCode::FORBIDDEN);
    assert_eq!(set_list(&app, &owner, "cats", "block", &[&alice]).await, StatusCode::OK);
    assert_eq!(set_list(&app, &owner, "cats", "nonsense", &[&alice]).await, StatusCode::BAD_REQUEST);

    assert_eq!(test::call_service(&app, post("after")).await.status(), StatusCode::FORBIDDEN);
    let rate = authed(
        test::TestRequest::put()
            .uri(&spec::path(spec::social::RATING, "{id}", &id))
            .set_json(RateRequest::sign(&alice, "videos.example", Rated::Video(&id), Some(Vote::Like))),
        &token,
    );
    assert_eq!(test::call_service(&app, rate).await.status(), StatusCode::FORBIDDEN);
    let list = json_of(test::call_service(&app, test::TestRequest::get().uri(&comments).to_request()).await).await;
    assert_eq!(list, json!([]), "their comment is hidden");
    // Watching still works: blocking only stops interaction.
    let res = test::call_service(&app, test::TestRequest::get().uri(&format!("/stream/{id}")).to_request()).await;
    assert_eq!(res.status(), StatusCode::OK);

    assert_eq!(set_list(&app, &owner, "cats", "block", &[]).await, StatusCode::OK);
    let list = json_of(test::call_service(&app, test::TestRequest::get().uri(&comments).to_request()).await).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "unblocking brings it back");
}

#[tokio::test]
async fn private_feeds_are_for_members() {
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let owner = login(&app, &f.admin).await;
    let member = named("Member");
    let member_token = login(&app, &member).await;
    let bob = login(&app, &f.bob).await;
    assert_eq!(set_access(&app, &owner, "cats", "private").await, StatusCode::OK);
    assert_eq!(set_list(&app, &owner, "cats", "allow", &[&member]).await, StatusCode::OK);
    let get = |uri: &str| test::TestRequest::get().uri(uri);

    // The feed: anonymous → sign in, unlisted → no, listed or owner → yes, with tokens.
    assert_eq!(test::call_service(&app, get("/feeds/cats.xml").to_request()).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(test::call_service(&app, authed(get("/feeds/cats.xml"), &bob)).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(test::call_service(&app, authed(get("/feeds/cats.xml"), &owner)).await.status(), StatusCode::OK);
    let res = test::call_service(&app, authed(get("/feeds/cats.xml"), &member_token)).await;
    assert_eq!(res.headers().get(header::CACHE_CONTROL).unwrap(), "private, no-store");
    let feed = srv_core::feed::Feed::from_xml(&test::read_body(res).await).unwrap();
    assert_eq!(feed.access, srv_core::feed::Access::Private);
    let post = &feed.videos[0];
    let local = |url: &str| url.strip_prefix("https://videos.example").unwrap().to_string();
    let stream = local(&post.src_set[0].url);
    assert!(stream.contains("?access="), "{stream}");

    // The stream works with the token (players can't send headers), and not without.
    let res = test::call_service(&app, get(&stream).insert_header((header::RANGE, "bytes=0-9")).to_request()).await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(test::call_service(&app, get(&format!("/stream/{id}")).to_request()).await.status(), StatusCode::UNAUTHORIZED);
    // A token for another feed doesn't work, and nor does a login token.
    assert_eq!(test::call_service(&app, get(&format!("/stream/{id}?access={member_token}")).to_request()).await.status(), StatusCode::UNAUTHORIZED);

    // Comments: members only, with the token from the feed or a login.
    let comments = local(post.comment_url.as_ref().unwrap());
    assert_eq!(test::call_service(&app, get(&comments).to_request()).await.status(), StatusCode::OK);
    let bare = spec::path(spec::social::COMMENTS, "{id}", &id);
    assert_eq!(test::call_service(&app, get(&bare).to_request()).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(test::call_service(&app, authed(get(&bare), &bob)).await.status(), StatusCode::FORBIDDEN);

    // Removing a member stops their token at once.
    assert_eq!(set_list(&app, &owner, "cats", "allow", &[]).await, StatusCode::OK);
    assert_eq!(test::call_service(&app, get(&stream).to_request()).await.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn teasers_show_the_feed_but_not_the_videos() {
    let f = fixture();
    let app = app!(f);
    let id = video_fixture(&app, &f).await;
    let owner = login(&app, &f.admin).await;
    let bob = login(&app, &f.bob).await;
    assert_eq!(set_access(&app, &owner, "cats", "teaser").await, StatusCode::OK);
    let get = |uri: &str| test::TestRequest::get().uri(uri);

    let xml = test::call_and_read_body(&app, get("/feeds/cats.xml").to_request()).await;
    let feed = srv_core::feed::Feed::from_xml(&xml).unwrap();
    assert_eq!(feed.access, srv_core::feed::Access::Teaser);
    assert!(!feed.videos[0].src_set[0].url.contains("access="));
    assert_eq!(test::call_service(&app, get(&format!("/stream/{id}")).to_request()).await.status(), StatusCode::UNAUTHORIZED);
    // Signed in but not listed: the same public teaser.
    let xml = test::call_and_read_body(&app, authed(get("/feeds/cats.xml"), &bob)).await;
    assert!(!String::from_utf8_lossy(&xml).contains("access="));

    let lists = json_of(test::call_service(&app, authed(get(&spec::path(spec::access::ACCESS, "{slug}", "cats")), &owner)).await).await;
    assert_eq!(lists, json!({ "access": "teaser", "block": [], "allow": [] }));
    assert_eq!(set_access(&app, &bob, "cats", "public").await, StatusCode::FORBIDDEN);
    assert_eq!(set_access(&app, &owner, "cats", "secret").await, StatusCode::BAD_REQUEST);
}

// ---- Real conversions ----

const META: &[u8] = br#"{"title":"Clip","thumbnail":null,"description":"","tags":[],"references":{},"related":[]}"#;

/// A fixture that really converts video, or `None` (with a notice) if there's no ffmpeg here.
fn converting_fixture(test: &str) -> Option<Fixture> {
    let config = TranscodeConfig::default();
    if transcode::available(&config) {
        Some(fixture_with(config))
    } else {
        eprintln!("skipping {test}: ffmpeg isn't installed");
        None
    }
}

/// An 8 second clip, tagged with metadata that should not survive conversion.
fn clip(dir: &Path, name: &str, size: &str, codecs: &[&str]) -> Vec<u8> {
    let path = dir.join(name);
    let status = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-v", "error"])
        .args(["-f", "lavfi", "-i", &format!("testsrc2=s={size}:r=15:d=8")])
        .args(["-f", "lavfi", "-i", "sine=f=440:d=8"])
        .args(["-metadata", "title=secret-location"])
        .args(codecs)
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::read(path).unwrap()
}

const WEBM: &[&str] = &["-c:v", "libvpx-vp9", "-cpu-used", "8", "-deadline", "realtime", "-c:a", "libopus"];
const H264: &[&str] = &["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"];

/// Uploads `video` to a new feed called "cats", and returns the response.
async fn upload_clip(app: &App, f: &Fixture, video: &[u8]) -> ServiceResponse {
    let admin = login(app, &f.admin).await;
    assert_eq!(create_feed(app, &admin, &f.admin, "cats").await, StatusCode::OK);
    upload_file(app, &admin, "cats", META, video).await
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Asserts the file is H.264 and AAC with its index first and its metadata gone.
fn assert_is_master(bytes: &[u8], dir: &Path) {
    let path = dir.join("master-check.mp4");
    std::fs::write(&path, bytes).unwrap();
    let info = transcode::probe(&TranscodeConfig::default(), &path).unwrap();
    assert_eq!((info.video_codec.as_str(), info.pixel_format.as_str(), info.audio_codec.as_deref()), ("h264", "yuv420p", Some("aac")));
    let position = |atom: &[u8]| bytes.windows(4).position(|w| w == atom).unwrap();
    assert!(position(b"moov") < position(b"mdat"), "not set up for streaming");
    assert!(!contains(bytes, b"secret-location"), "metadata survived");
}

#[tokio::test]
async fn converts_uploads_before_showing_them() {
    let Some(f) = converting_fixture("converts_uploads_before_showing_them") else { return };
    let app = app!(f);
    let get = |uri: &str| test::TestRequest::get().uri(uri).to_request();
    let source = clip(&f.data_dir, "source.webm", "1280x720", WEBM);

    let res = upload_clip(&app, &f, &source).await;
    assert_eq!(res.status(), StatusCode::OK);
    let info = json_of(res).await;
    let id = info["id"].as_str().unwrap().to_string();
    assert_eq!(info["status"], "pending");

    // Viewers can't see it yet.
    let hidden = || srv_core::protocol::FEED_ROUTE.replace("{slug}", "cats");
    let xml = test::call_and_read_body(&app, get(&hidden())).await;
    assert!(!contains(&xml, id.as_bytes()));
    assert_eq!(test::call_service(&app, get(&format!("/stream/{id}"))).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(test::call_service(&app, get(&format!("/stream/{id}/hls"))).await.status(), StatusCode::NOT_FOUND);

    assert!(crate::worker::run_next_job(&f.state).await.unwrap());
    assert!(!crate::worker::run_next_job(&f.state).await.unwrap());

    // Now they can, as a master and a scalable source.
    let xml = test::call_and_read_body(&app, get(&hidden())).await;
    let feed = srv_core::feed::Feed::from_xml(&xml).unwrap();
    let sources = &feed.videos[0].src_set;
    assert_eq!((sources[0].mime.as_str(), sources[0].dimensions), ("video/mp4", Some((1280, 720))));
    assert!(sources[1].is_dynamic());
    let master = test::call_and_read_body(&app, get(&format!("/stream/{id}"))).await;
    assert_is_master(&master, f._dir.path());
    assert_eq!(files_under(&f.data_dir, "videos"), 1); // the upload is gone, and no scratch files

    // Only the resolutions that fit are offered.
    let local = |url: &str| url.strip_prefix("https://videos.example").unwrap().to_string();
    let listing = test::call_and_read_body(&app, get(&local(&sources[1].url))).await;
    let listing = String::from_utf8_lossy(&listing);
    assert!(listing.contains("hls?d=854x480\n") && listing.contains("hls?d=1280x720\n") && !listing.contains("1080"), "{listing}");

    let media = test::call_and_read_body(&app, get(&local(&sources[1].at_dimensions(1920, 1080)))).await;
    let media = String::from_utf8_lossy(&media);
    assert!(media.contains("hls/720/0.ts\n") && media.contains("#EXT-X-ENDLIST"), "{media}");
    assert_eq!(media.matches("#EXTINF").count(), 2); // 8 seconds: 6 + 2
    let bad = format!("/stream/{id}/hls?d=huge");
    assert_eq!(test::call_service(&app, get(&bad)).await.status(), StatusCode::BAD_REQUEST);

    // A segment is encoded on request, at the right size, then comes from the cache.
    let segment_uri = format!("/stream/{id}/hls/480/1.ts");
    let res = test::call_service(&app, get(&segment_uri)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get(header::CONTENT_TYPE).unwrap(), transcode::SEGMENT_MIME);
    let segment = test::read_body(res).await;
    let segment_file = f.data_dir.join("segment-check.ts");
    std::fs::write(&segment_file, &segment).unwrap();
    // Not with `probe`, which is only for uploads, and a segment isn't a format they can be in.
    let probed = std::process::Command::new(TranscodeConfig::default().ffprobe())
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,codec_name", "-of", "csv=p=0"])
        .arg(&segment_file)
        .output()
        .unwrap();
    // Some versions list a stream again under its program, so it can appear more than once.
    assert_eq!(String::from_utf8_lossy(&probed.stdout).lines().next(), Some("h264,854,480"));

    let cached = transcode::segment_path(&f.data_dir, &id, 480, 1);
    let written = std::fs::metadata(&cached).unwrap().modified().unwrap();
    let res = test::call_service(&app, test::TestRequest::get().uri(&segment_uri).insert_header((header::RANGE, "bytes=0-187")).to_request()).await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(std::fs::metadata(&cached).unwrap().modified().unwrap(), written);

    // Nothing but real segments of real resolutions.
    for uri in [format!("/stream/{id}/hls/1080/0.ts"), format!("/stream/{id}/hls/333/0.ts"), format!("/stream/{id}/hls/720/2.ts"), format!("/stream/{id}/hls/720/x.ts")] {
        assert_eq!(test::call_service(&app, get(&uri)).await.status(), StatusCode::NOT_FOUND, "{uri}");
    }

    // Removing the video removes its segments.
    let admin = login(&app, &f.admin).await;
    let video_uri = spec::path(spec::videos::VIDEO, "{id}", &id);
    let res = test::call_service(&app, authed(test::TestRequest::delete().uri(&video_uri), &admin)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(files_under(&f.data_dir, "cache"), 0);
    assert_eq!(files_under(&f.data_dir, "videos"), 0);
}

#[tokio::test]
async fn compatible_uploads_are_only_rewrapped() {
    let Some(f) = converting_fixture("compatible_uploads_are_only_rewrapped") else { return };
    let app = app!(f);
    let source = clip(&f.data_dir, "source.mp4", "1280x720", H264);
    let id = json_of(upload_clip(&app, &f, &source).await).await["id"].as_str().unwrap().to_string();
    assert!(crate::worker::run_next_job(&f.state).await.unwrap());

    let req = test::TestRequest::get().uri(&format!("/stream/{id}")).to_request();
    let master = test::call_and_read_body(&app, req).await;
    assert_is_master(&master, f._dir.path());
    // ultrafast is far larger than the medium preset could make it: it wasn't re-encoded.
    let difference = (source.len() as i64 - master.len() as i64).unsigned_abs();
    assert!(difference < 2_000, "{} became {}", source.len(), master.len());
}

#[tokio::test]
async fn unreadable_uploads_fail_when_converted() {
    let Some(f) = converting_fixture("unreadable_uploads_fail_when_converted") else { return };
    let app = app!(f);
    // A valid header on garbage: passes the magic bytes check, but ffprobe knows better.
    let info = json_of(upload_clip(&app, &f, &mp4()).await).await;
    let id = info["id"].as_str().unwrap().to_string();
    assert_eq!(info["status"], "pending");
    assert!(crate::worker::run_next_job(&f.state).await.unwrap());

    let admin = login(&app, &f.admin).await;
    let uri = spec::path(spec::videos::FEED_VIDEOS, "{slug}", "cats");
    let list = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&uri), &admin)).await).await["videos"].clone();
    assert_eq!(list[0]["status"], "failed");
    assert!(list[0]["status_error"].as_str().unwrap().contains("can't be read"), "{list}");
    let req = test::TestRequest::get().uri(&format!("/stream/{id}")).to_request();
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn failed_conversions_are_reported_to_the_owner() {
    let Some(f) = converting_fixture("failed_conversions_are_reported_to_the_owner") else { return };
    let app = app!(f);
    let source = clip(&f.data_dir, "source.webm", "1280x720", WEBM);
    let id = json_of(upload_clip(&app, &f, &source).await).await["id"].as_str().unwrap().to_string();
    // The file goes bad after it was accepted.
    std::fs::write(f.data_dir.join(format!("videos/{id}.webm")), b"gone bad").unwrap();
    assert!(crate::worker::run_next_job(&f.state).await.unwrap());

    let admin = login(&app, &f.admin).await;
    let uri = spec::path(spec::videos::FEED_VIDEOS, "{slug}", "cats");
    let list = json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&uri), &admin)).await).await["videos"].clone();
    assert_eq!(list[0]["status"], "failed");
    assert!(list[0]["status_error"].as_str().unwrap().contains("can't be read"), "{list}");

    let req = test::TestRequest::get().uri(&format!("/stream/{id}")).to_request();
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::NOT_FOUND);
    let req = test::TestRequest::get().uri("/feeds/cats.xml").to_request();
    assert!(!contains(&test::call_and_read_body(&app, req).await, id.as_bytes()));
    // The owner can clear it up.
    let video_uri = spec::path(spec::videos::VIDEO, "{id}", &id);
    let res = test::call_service(&app, authed(test::TestRequest::delete().uri(&video_uri), &admin)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(files_under(&f.data_dir, "videos"), 0);
}

#[tokio::test]
async fn without_ffmpeg_uploads_publish_as_they_are() {
    let f = fixture_with(TranscodeConfig { ffmpeg_bin: Some("/nonexistent/ffmpeg".into()), ..Default::default() });
    let app = app!(f);
    let video = mp4();
    let info = json_of(upload_clip(&app, &f, &video).await).await;
    let id = info["id"].as_str().unwrap().to_string();
    assert_eq!(info["status"], "ready");

    let req = test::TestRequest::get().uri("/feeds/cats.xml").to_request();
    let feed = srv_core::feed::Feed::from_xml(&test::call_and_read_body(&app, req).await).unwrap();
    assert_eq!(feed.videos[0].src_set.len(), 1);
    let req = test::TestRequest::get().uri(&format!("/stream/{id}")).to_request();
    assert_eq!(test::call_and_read_body(&app, req).await.as_ref(), video.as_slice());
    let req = test::TestRequest::get().uri(&format!("/stream/{id}/hls")).to_request();
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::NOT_FOUND);
}

/// Another daemon on the same data, as if the first was restarted with a different config.
fn restarted_with(f: &Fixture, transcode: TranscodeConfig) -> Engine {
    let config = HostConfig { transcode, ..f.state.config.clone() };
    Engine::standalone(config, Default::default()).unwrap()
}

#[tokio::test]
async fn videos_wait_for_ffmpeg_to_come_back() {
    let Some(f) = converting_fixture("videos_wait_for_ffmpeg_to_come_back") else { return };
    let app = app!(f);
    let source = clip(&f.data_dir, "source.webm", "1280x720", WEBM);
    let info = json_of(upload_clip(&app, &f, &source).await).await;
    let id = info["id"].as_str().unwrap().to_string();
    assert_eq!(info["status"], "pending");

    let admin = login(&app, &f.admin).await;
    let uri = spec::path(spec::videos::FEED_VIDEOS, "{slug}", "cats");
    let status = async || json_of(test::call_service(&app, authed(test::TestRequest::get().uri(&uri), &admin)).await).await["videos"][0]["status"].clone();

    let missing = restarted_with(&f, TranscodeConfig { ffmpeg_bin: Some("/nonexistent/ffmpeg".into()), ..Default::default() });
    assert!(!crate::worker::run_next_job(&missing).await.unwrap());
    assert_eq!(status().await, "pending");

    assert!(crate::worker::run_next_job(&f.state).await.unwrap());
    assert_eq!(status().await, "ready");
    let req = test::TestRequest::get().uri(&format!("/stream/{id}")).to_request();
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn turning_transcoding_off_stops_scaling_but_not_playback() {
    let Some(f) = converting_fixture("turning_transcoding_off_stops_scaling_but_not_playback") else { return };
    let app = app!(f);
    let source = clip(&f.data_dir, "source.mp4", "1280x720", H264);
    let id = json_of(upload_clip(&app, &f, &source).await).await["id"].as_str().unwrap().to_string();
    assert!(crate::worker::run_next_job(&f.state).await.unwrap());
    let get = |uri: String| test::TestRequest::get().uri(&uri).to_request();
    assert_eq!(test::call_service(&app, get(format!("/stream/{id}/hls"))).await.status(), StatusCode::OK);

    let off = restarted_with(&f, TranscodeConfig { enabled: false, ..Default::default() });
    let app = off.router();
    for uri in [format!("/stream/{id}/hls"), format!("/stream/{id}/hls?d=1280x720"), format!("/stream/{id}/hls/720/0.ts")] {
        assert_eq!(test::call_service(&app, get(uri.clone())).await.status(), StatusCode::NOT_FOUND, "{uri}");
    }
    assert_eq!(test::call_service(&app, get(format!("/stream/{id}"))).await.status(), StatusCode::OK);
    let feed = srv_core::feed::Feed::from_xml(&test::call_and_read_body(&app, get("/feeds/cats.xml".into())).await).unwrap();
    assert_eq!(feed.videos[0].src_set.len(), 1);
}

#[tokio::test]
async fn the_segment_cache_is_trimmed_with_transcoding_off() {
    let f = fixture();
    let segment = transcode::segment_path(&f.data_dir, "vid", 720, 0);
    std::fs::create_dir_all(segment.parent().unwrap()).unwrap();
    std::fs::write(&segment, b"ts").unwrap();

    let off = restarted_with(&f, TranscodeConfig { enabled: false, cache_max_bytes: 0, ..Default::default() });
    tokio::spawn(crate::worker::run(off));
    for _ in 0..100 {
        if !segment.exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the segment is still there");
}

#[tokio::test]
async fn scaled_video_follows_the_feeds_access_rules() {
    let Some(f) = converting_fixture("scaled_video_follows_the_feeds_access_rules") else { return };
    let app = app!(f);
    let source = clip(&f.data_dir, "source.mp4", "1280x720", H264);
    let id = json_of(upload_clip(&app, &f, &source).await).await["id"].as_str().unwrap().to_string();
    assert!(crate::worker::run_next_job(&f.state).await.unwrap());

    let owner = login(&app, &f.admin).await;
    let member = named("Member");
    let member_token = login(&app, &member).await;
    assert_eq!(set_access(&app, &owner, "cats", "private").await, StatusCode::OK);
    assert_eq!(set_list(&app, &owner, "cats", "allow", &[&member]).await, StatusCode::OK);
    let get = |uri: &str| test::TestRequest::get().uri(uri);

    // Without a token: nothing, not even for a segment that's already cached.
    for uri in [format!("/stream/{id}/hls"), format!("/stream/{id}/hls?d=1280x720"), format!("/stream/{id}/hls/480/0.ts")] {
        assert_eq!(test::call_service(&app, get(&uri).to_request()).await.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }

    // A member follows the token from the feed, through the playlists, to a segment.
    let xml = test::call_and_read_body(&app, authed(get("/feeds/cats.xml"), &member_token)).await;
    let feed = srv_core::feed::Feed::from_xml(&xml).unwrap();
    let hls = &feed.videos[0].src_set[1];
    let local = |url: &str| url.strip_prefix("https://videos.example").unwrap().to_string();

    let res = test::call_service(&app, get(&local(&hls.url)).to_request()).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get(header::CACHE_CONTROL).unwrap(), "private, no-store");
    let listing = String::from_utf8(test::read_body(res).await.to_vec()).unwrap();
    let media_uri = listing.lines().find(|l| l.starts_with("hls?")).unwrap();
    assert!(media_uri.contains("access="), "{listing}");

    let media = test::call_and_read_body(&app, get(&format!("/stream/{id}/{media_uri}")).to_request()).await;
    let media = String::from_utf8(media.to_vec()).unwrap();
    let segment_uri = media.lines().find(|l| l.starts_with("hls/")).unwrap();
    assert!(segment_uri.contains("?access="), "{media}");
    let res = test::call_service(&app, get(&format!("/stream/{id}/{segment_uri}")).to_request()).await;
    assert_eq!(res.status(), StatusCode::OK);

    // Removed members lose access at once, even to what's cached.
    assert_eq!(set_list(&app, &owner, "cats", "allow", &[]).await, StatusCode::OK);
    let res = test::call_service(&app, get(&format!("/stream/{id}/{segment_uri}")).to_request()).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}
