//! What scenarios are written with: a host to talk to, raw HTTP, and the signing clients do.
//!
//! Routes and signed messages are spelled out here and in the scenarios, rather than taken from
//! `srv-core`, so that changing the protocol by accident fails this suite instead of changing
//! both sides of it.
use anyhow::{Context as _, Result, bail, ensure};
use reqwest::{
    Client, Method, StatusCode, Url,
    header::{HeaderMap, HeaderName},
};
use rsa::RsaPrivateKey;
use serde_json::{Value, json};
use srv_core::{
    account::{self, Account},
    feed::Feed,
    unix_now, unix_now_ms,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// `assert_eq`, as an error naming what was being checked.
#[macro_export]
macro_rules! check_eq {
    ($left:expr, $right:expr, $($what:tt)+) => {{
        match (&$left, &$right) {
            (left, right) => anyhow::ensure!(left == right, "{}: got {left:?}, expected {right:?}", format_args!($($what)+)),
        }
    }};
}

/// How long a conversion may take before a scenario gives up on it.
const CONVERSION_TIMEOUT: Duration = Duration::from_secs(120);

pub struct Host {
    pub base: Url,
    /// Who can manage the host. None if only what viewers see is being checked.
    pub admin: Option<Account>,
    pub transcoding: bool,
    /// The video scenarios upload. A real one if the host transcodes, as it would refuse a fake.
    pub clip: Vec<u8>,
    pub http: Client,
    pub large_upload_mib: Option<u64>,
    pub signed_media: bool,
}

/// A response, read in full.
pub struct Res {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    what: String,
}

impl Res {
    /// This response, if it has `status`.
    pub fn expect(self, status: StatusCode) -> Result<Self> {
        ensure!(
            self.status == status,
            "{}: got {}, expected {status}. Body: {}",
            self.what,
            self.status,
            String::from_utf8_lossy(&self.body[..self.body.len().min(500)]),
        );
        Ok(self)
    }

    pub fn ok(self) -> Result<Self> {
        self.expect(StatusCode::OK)
    }

    pub fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.body).with_context(|| format!("{}: body isn't JSON", self.what))
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

/// A request being built.
pub struct Req {
    builder: reqwest::RequestBuilder,
    what: String,
}

impl Req {
    pub fn token(mut self, token: &str) -> Self {
        self.builder = self.builder.bearer_auth(token);
        self
    }

    pub fn json(mut self, body: &Value) -> Self {
        self.builder = self.builder.header("content-type", "application/json").body(body.to_string());
        self
    }

    pub fn bytes(mut self, body: Vec<u8>) -> Self {
        self.builder = self.builder.body(body);
        self
    }

    pub fn header(mut self, name: &'static str, value: &str) -> Self {
        self.builder = self.builder.header(HeaderName::from_static(name), value);
        self
    }

    pub async fn send(self) -> Result<Res> {
        let response = self.builder.send().await.with_context(|| self.what.clone())?;
        let (status, headers) = (response.status(), response.headers().clone());
        let body = response.bytes().await.with_context(|| self.what.clone())?.to_vec();
        Ok(Res { status, headers, body, what: self.what })
    }

    /// Stops reading the body once there's more than `max` bytes of it, as a host might send a whole video when asked for
    /// part of it.
    pub async fn send_up_to(self, max: usize) -> Result<Res> {
        let mut response = self.builder.send().await.with_context(|| self.what.clone())?;
        let (status, headers) = (response.status(), response.headers().clone());
        let mut body = Vec::new();
        while body.len() <= max
            && let Some(chunk) = response.chunk().await.with_context(|| self.what.clone())?
        {
            body.extend_from_slice(&chunk);
        }
        Ok(Res { status, headers, body, what: self.what })
    }

    /// Sends something a host should refuse with `status` without needing to read all of it. It's
    /// allowed to close the connection as soon as it knows, while a client is still sending, in
    /// which case the client may never see the answer: that counts, but not failing to connect.
    pub async fn refused(self, status: StatusCode) -> Result<()> {
        match self.send().await {
            Ok(res) => res.expect(status).map(drop),
            Err(e) if e.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_connect() || e.is_timeout()) => Err(e),
            Err(_) => Ok(()),
        }
    }
}

/// One scenario's view of the host. Everything it creates is unique to it, so scenarios can run
/// at once, and against a host that's already in use.
pub struct Ctx {
    pub host: Arc<Host>,
    feeds: Mutex<Vec<String>>,
}

impl Ctx {
    pub fn new(host: Arc<Host>) -> Self {
        Self { host, feeds: Mutex::default() }
    }

    /// What logins and signatures name: the host's `host[:port]`, plus any path it's under.
    pub fn audience(&self) -> String {
        let base = &self.host.base;
        let port = base.port().map_or(String::new(), |port| format!(":{port}"));
        format!("{}{port}{}", base.host_str().unwrap_or_default(), base.path().trim_end_matches('/')).to_lowercase()
    }

    pub fn admin(&self) -> &Account {
        self.host.admin.as_ref().expect("only scenarios that manage the host ask for this")
    }

    /// `target` is a path on this host, or a full URL (as feeds and playlists give).
    pub fn url(&self, target: &str) -> String {
        if target.contains("://") {
            target.to_string()
        } else {
            format!("{}{target}", self.host.base.as_str().trim_end_matches('/'))
        }
    }

    fn request(&self, method: Method, target: &str) -> Req {
        let url = self.url(target);
        let what = format!("{method} {url}");
        Req { builder: self.host.http.request(method, url), what }
    }

    pub fn get(&self, target: &str) -> Req {
        self.request(Method::GET, target)
    }

    pub fn post(&self, target: &str) -> Req {
        self.request(Method::POST, target)
    }

    pub fn put(&self, target: &str) -> Req {
        self.request(Method::PUT, target)
    }

    pub fn delete(&self, target: &str) -> Req {
        self.request(Method::DELETE, target)
    }

    pub fn head(&self, target: &str) -> Req {
        self.request(Method::HEAD, target)
    }

    /// What a browser asks before letting a page on another site send `method`.
    pub async fn preflight(&self, target: &str, method: &str) -> Result<Res> {
        self.request(Method::OPTIONS, target)
            .header("origin", "https://another-site.example")
            .header("access-control-request-method", method)
            .send()
            .await
    }

    // ---- Logging in ----

    /// Asks for a nonce and signs it for `audience`, giving the body of a token request.
    pub async fn signed_challenge(&self, who: &Account, audience: &str) -> Result<Value> {
        let public_key = pem(who);
        let challenge = self.post("/api/v1/auth/challenge").json(&json!({ "public_key": public_key })).send().await?.ok()?.json()?;
        let nonce = challenge["nonce"].as_str().context("the challenge has no nonce")?;
        let signature = who.sign(format!("srv-auth-v1\n{audience}\n{nonce}").as_bytes());
        Ok(json!({ "public_key": public_key, "nonce": nonce, "audience": audience, "signature": signature }))
    }

    /// The whole login, signed for `audience`.
    pub async fn login_for(&self, who: &Account, audience: &str) -> Result<Res> {
        let body = self.signed_challenge(who, audience).await?;
        self.post("/api/v1/auth/token").json(&body).send().await
    }

    /// Logs in, returning the bearer token.
    pub async fn login(&self, who: &Account) -> Result<String> {
        let token = self.login_for(who, &self.audience()).await?.ok()?.json()?;
        Ok(token["token"].as_str().context("the login gave no token")?.to_string())
    }

    pub async fn admin_token(&self) -> Result<String> {
        self.login(self.admin()).await
    }

    // ---- Feeds ----

    /// Creates a feed with a unique slug, owned by `owner`, removed again when the scenario ends.
    pub async fn new_feed(&self, token: &str, owner: &Account) -> Result<String> {
        let slug = format!("conformance-{:016x}", rand::random::<u64>());
        self.create_feed(token, owner, &slug).await?.ok()?;
        self.feeds.lock().unwrap().push(slug.clone());
        Ok(slug)
    }

    pub async fn create_feed(&self, token: &str, owner: &Account, slug: &str) -> Result<Res> {
        let body = json!({ "slug": slug, "owner_key": pem(owner), "title": slug, "link": "", "description": "" });
        self.post("/api/v1/feeds").token(token).json(&body).send().await
    }

    /// Fetches and parses a feed, logged in if `token` is given.
    pub async fn feed(&self, slug: &str, token: Option<&str>) -> Result<Feed> {
        let mut req = self.get(&format!("/feeds/{slug}.xml"));
        if let Some(token) = token {
            req = req.token(token);
        }
        parse_feed(&req.send().await?.ok()?.body)
    }

    pub async fn set_access(&self, token: &str, slug: &str, mode: &str) -> Result<Res> {
        self.put(&format!("/api/v1/feeds/{slug}/access")).token(token).json(&json!({ "access": mode })).send().await
    }

    pub async fn set_list(&self, token: &str, slug: &str, kind: &str, who: &[&Account]) -> Result<Res> {
        let entries: Vec<_> = who.iter().map(|a| json!({ "fingerprint": a.fingerprint(), "note": "conformance" })).collect();
        self.put(&format!("/api/v1/feeds/{slug}/access/{kind}")).token(token).json(&Value::from(entries)).send().await
    }

    /// Removes what this scenario made. Failures don't matter: it's only tidying up.
    pub async fn clean_up(&self) {
        let feeds = std::mem::take(&mut *self.feeds.lock().unwrap());
        if feeds.is_empty() {
            return;
        }
        let Ok(token) = self.admin_token().await else { return };
        for slug in feeds {
            let _ = self.delete(&format!("/api/v1/feeds/{slug}")).token(&token).send().await;
        }
    }

    // ---- Videos ----

    /// Uploads `video` in parts, returning its id without waiting for it to be converted.
    pub async fn upload(&self, token: &str, slug: &str, video: &[u8]) -> Result<String> {
        let info = self.upload_with_meta(token, slug, &meta("Clip"), video).await?;
        Ok(info["id"].as_str().context("the upload gave no id")?.to_string())
    }

    /// Uploads `video` in parts, returning the finished upload's response.
    pub async fn upload_with_meta(&self, token: &str, slug: &str, meta: &[u8], video: &[u8]) -> Result<Value> {
        let session = self.start_upload_with(token, slug, meta, video.len()).await?;
        let (id, count) = (session["id"].as_str().context("no upload id")?, session["part_count"].as_u64().context("no part count")?);
        let mut parts = Vec::new();
        for number in 1..=count {
            parts.push(json!({ "number": number, "etag": self.send_part(token, &session, video, number).await? }));
        }
        self.post(&format!("/api/v1/uploads/{id}/complete")).token(token).json(&json!({ "parts": parts })).send().await?.ok()?.json()
    }

    /// Starts an upload in parts of `size` bytes.
    pub async fn start_upload(&self, token: &str, slug: &str, size: usize) -> Result<Value> {
        self.start_upload_with(token, slug, &meta("Parts"), size).await
    }

    async fn start_upload_with(&self, token: &str, slug: &str, meta: &[u8], size: usize) -> Result<Value> {
        let body = json!({ "meta": serde_json::from_slice::<Value>(meta)?, "size": size });
        self.post(&format!("/api/v1/feeds/{slug}/uploads")).token(token).json(&body).send().await?.ok()?.json()
    }

    /// Sends one part of `video`, as an upload's session divides it, returning its etag. Finds
    /// where to send it first, and sends no login, as it could be going to another service.
    pub async fn send_part(&self, token: &str, session: &Value, video: &[u8], number: u64) -> Result<String> {
        let url = self.part_url(token, session, number).await?;
        let part_size = session["part_size"].as_u64().context("no part size")? as usize;
        let start = (number as usize - 1) * part_size;
        let bytes = video[start..(start + part_size).min(video.len())].to_vec();
        let res = self.put(&url).bytes(bytes).send().await?.ok()?;
        Ok(res.header("etag").context("a part's response has no ETag")?.to_string())
    }

    pub async fn part_url(&self, token: &str, session: &Value, number: u64) -> Result<String> {
        let id = session["id"].as_str().context("no upload id")?;
        let urls = self.post(&format!("/api/v1/uploads/{id}/parts")).token(token).json(&json!({ "numbers": [number] })).send().await?.ok()?.json()?;
        check_eq!(urls["parts"][0]["number"], json!(number), "the number of the part asked for");
        Ok(urls["parts"][0]["url"].as_str().context("no part URL")?.to_string())
    }

    /// The video's entry in its feed's management list.
    pub async fn listed(&self, token: &str, slug: &str, id: &str) -> Result<Value> {
        let list = self.get(&format!("/api/v1/feeds/{slug}/videos")).token(token).send().await?.ok()?.json()?;
        list["videos"]
            .as_array()
            .and_then(|videos| videos.iter().find(|v| v["id"] == id))
            .cloned()
            .with_context(|| format!("video {id} isn't listed"))
    }

    /// Waits until a video is published.
    pub async fn until_ready(&self, token: &str, slug: &str, id: &str) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < CONVERSION_TIMEOUT {
            let video = self.listed(token, slug, id).await?;
            match video["status"].as_str() {
                Some("ready") => return Ok(()),
                Some("failed") => bail!("converting {id} failed: {}", video["status_error"]),
                _ => tokio::time::sleep(Duration::from_millis(250)).await,
            }
        }
        bail!("video {id} still wasn't ready after {CONVERSION_TIMEOUT:?}")
    }

    /// A new feed owned by the admin with one published video: `(admin token, slug, video id)`.
    pub async fn published_video(&self) -> Result<(String, String, String)> {
        let token = self.admin_token().await?;
        let slug = self.new_feed(&token, self.admin()).await?;
        let id = self.upload(&token, &slug, &self.host.clip).await?;
        self.until_ready(&token, &slug, &id).await?;
        Ok((token, slug, id))
    }

    // ---- Comments and ratings ----

    /// A comment signed by `who`, under their current name.
    pub fn comment(&self, who: &Account, video: &str, parent: Option<&str>, body: &str) -> Value {
        self.comment_at(who, &self.audience(), video, parent, body, unix_now())
    }

    pub fn comment_at(&self, who: &Account, audience: &str, video: &str, parent: Option<&str>, body: &str, at: u64) -> Value {
        let name = who.display_name();
        let message = format!("srv-comment-v1\n{audience}\n{video}\n{}\n{at}\n{name}\n{body}", parent.unwrap_or_default());
        json!({
            "public_key": pem(who), "audience": audience, "parent": parent, "name": name,
            "body": body, "created_at": at, "signature": who.sign(message.as_bytes()),
        })
    }

    /// A rating of a video, signed by `who`. Waits a moment first, as a rating must be newer than
    /// the last.
    pub async fn rate_video(&self, who: &Account, video: &str, vote: Option<&str>) -> Value {
        tokio::time::sleep(Duration::from_millis(2)).await;
        self.rating(who, "srv-rating-v1", video, vote, unix_now_ms())
    }

    pub async fn rate_comment(&self, who: &Account, comment: &str, vote: Option<&str>) -> Value {
        tokio::time::sleep(Duration::from_millis(2)).await;
        self.rating(who, "srv-comment-rating-v1", comment, vote, unix_now_ms())
    }

    /// A rating signed as `kind`, at the given time.
    pub fn rating(&self, who: &Account, kind: &str, target: &str, vote: Option<&str>, at_ms: u64) -> Value {
        let audience = self.audience();
        let message = format!("{kind}\n{audience}\n{target}\n{at_ms}\n{}", vote.unwrap_or("none"));
        json!({ "public_key": pem(who), "audience": audience, "vote": vote, "rated_at_ms": at_ms, "signature": who.sign(message.as_bytes()) })
    }
}

/// Parses a feed, failing if there's anything wrong with it, even if clients would put up with it.
pub fn parse_feed(xml: &[u8]) -> Result<Feed> {
    let (feed, problems) = Feed::from_xml_with_problems(xml)?;
    let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
    ensure!(problems.is_empty(), "the feed has mistakes in it: {}", problems.join("; "));
    Ok(feed)
}

pub fn pem(who: &Account) -> String {
    account::public_key_to_pem(&who.public_key())
}

/// A video's metadata, as JSON.
pub fn meta(title: &str) -> Vec<u8> {
    json!({ "title": title, "thumbnail": null, "description": "", "tags": [], "references": {}, "related": [] }).to_string().into_bytes()
}

/// A new account with a throwaway key. Small, as the slow part of a test run is making these.
pub async fn account(name: &str) -> Result<Account> {
    let name = name.to_string();
    tokio::task::spawn_blocking(move || {
        let mut account = Account::from_key(RsaPrivateKey::new(&mut rand::thread_rng(), 1024)?);
        account.username = Some(name);
        Ok(account)
    })
    .await?
}

/// Bytes that start like an MP4 but aren't one. Hosts that don't transcode can't tell.
pub fn fake_mp4() -> Vec<u8> {
    let mut bytes = b"\0\0\0\x18ftypisom\0\0\0\0".to_vec();
    bytes.resize(4000, 9);
    bytes
}

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage-bytes";

/// A playlist's links, resolved against where it came from.
pub fn playlist_links(playlist_url: &str, playlist: &str) -> Result<Vec<String>> {
    let base = Url::parse(playlist_url)?;
    playlist
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| Ok(base.join(line)?.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_specs_own_feeds_follow_it() {
        let page = include_str!("../../spec/Feeds.md");
        let examples: Vec<_> = page.split("```xml\n").skip(1).filter_map(|rest| rest.split("```").next()).collect();
        assert_eq!(examples.len(), 2);
        for xml in examples {
            assert_eq!(parse_feed(xml.as_bytes()).unwrap().videos.len(), 1, "{xml}");
        }
    }
}
