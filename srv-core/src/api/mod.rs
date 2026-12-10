//! The host management API: what the GUI (or any client) uses to run a host, local or remote.
//!
//! Each file is one domain: its route paths, request/response types, and (with the `client`
//! feature) the [`ApiClient`] calls for it. `srv-server/src/api/` mirrors these files with the
//! handlers, so a route's types, client and server code are always found under the same name.
//!
//! Auth: see [`auth`]. Every route except health, login and the public parts of [`social`]
//! needs a bearer token.
use serde::{Deserialize, Serialize};

pub mod access;
pub mod auth;
pub mod feeds;
pub mod server;
pub mod social;
pub mod uploads;
pub mod videos;

/// Body of every error response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
}

/// Fills `{name}` in a route template, e.g. `path(feeds::FEED, "{slug}", "cats")`.
pub fn path(template: &str, param: &str, value: &str) -> String {
    template.replace(param, value)
}

/// The `host[:port]` part of a URL, lowercased. Logins are bound to it (see [`auth`]).
pub fn authority_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    rest[..end].rsplit('@').next().unwrap_or_default().to_ascii_lowercase()
}

/// What logins and signatures are bound to: the authority of a host's base URL, plus its path if
/// it's mounted under one, lowercased. With the path, two hosts sharing an origin can't replay
/// each other's signatures.
pub fn audience_of(base_url: &str) -> String {
    let rest = base_url.split_once("://").map_or(base_url, |(_, rest)| rest);
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let path = rest.find('/').map_or("", |slash| rest[slash..].trim_end_matches('/'));
    format!("{}{}", authority_of(base_url), path.to_ascii_lowercase())
}

/// The part of a URL's path a host is mounted under, found from the routes every host serves
/// under its base: `/video/feeds/cats.xml` gives `/video`. Comes from the URL alone, as signing in
/// to a private feed has to happen before the feed can be read.
pub fn mount_path(path: &str) -> &str {
    let end = path.rfind("/api/v1/").or_else(|| path.rfind("/feeds/")).unwrap_or(0);
    &path[..end]
}

#[cfg(feature = "client")]
pub use client::{ApiClient, Session};

#[cfg(feature = "client")]
mod client {
    use reqwest::{RequestBuilder, Response, StatusCode, Url};
    use serde::de::DeserializeOwned;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    use super::ErrorBody;
    use crate::{Error, Result, account::Account, unix_now};

    /// Seconds before expiry at which a token is refreshed, so requests never race it.
    const REFRESH_MARGIN: u64 = 60;

    /// A logged-in session with a host.
    #[derive(Debug, Clone)]
    pub struct Session {
        pub token: String,
        pub expires_at: u64,
        pub fingerprint: String,
        pub is_admin: bool,
    }

    /// Talks to one host as one account. Cheap to clone; clones share the session.
    #[derive(Clone)]
    pub struct ApiClient {
        inner: Arc<Inner>,
    }

    struct Inner {
        http: reqwest::Client,
        base: Url,
        account: Account,
        session: Mutex<Option<Session>>,
    }

    impl std::fmt::Debug for ApiClient {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("ApiClient").field("base", &self.inner.base.as_str()).finish_non_exhaustive()
        }
    }

    impl ApiClient {
        /// Refuses plain `http://` except to this machine, so tokens never cross a network
        /// in cleartext.
        pub fn new(base_url: &str, account: Account) -> Result<Self> {
            let base = Url::parse(base_url).map_err(|e| Error::Invalid(format!("invalid host URL: {e}")))?;
            match base.scheme() {
                "https" => {}
                "http" if is_loopback(&base) => {}
                "http" => {
                    return Err(Error::Invalid(
                        "remote hosts must use https:// (put the daemon behind a TLS proxy)".into(),
                    ));
                }
                other => return Err(Error::Invalid(format!("unsupported URL scheme \"{other}\""))),
            }
            Ok(Self {
                inner: Arc::new(Inner {
                    http: reqwest::Client::new(),
                    base,
                    account,
                    session: Mutex::new(None),
                }),
            })
        }

        pub fn base_url(&self) -> &str {
            self.inner.base.as_str().trim_end_matches('/')
        }

        pub fn account(&self) -> &Account {
            &self.inner.account
        }

        pub(super) fn http(&self) -> &reqwest::Client {
            &self.inner.http
        }

        pub(super) fn url(&self, path: &str) -> String {
            format!("{}{path}", self.base_url())
        }

        /// The current session, logging in first if there isn't one or it's about to expire.
        pub async fn session(&self) -> Result<Session> {
            let mut session = self.inner.session.lock().await;
            match &*session {
                Some(s) if s.expires_at > unix_now() + REFRESH_MARGIN => Ok(s.clone()),
                _ => {
                    let fresh = self.login().await?;
                    *session = Some(fresh.clone());
                    Ok(fresh)
                }
            }
        }

        async fn forget_session(&self) {
            *self.inner.session.lock().await = None;
        }

        /// Sends an authenticated request, logging in again once if the token was rejected
        /// (e.g. the server restarted with a new secret). `build` may be called twice.
        pub(super) async fn authed<T: DeserializeOwned>(
            &self,
            build: impl Fn(&reqwest::Client) -> RequestBuilder,
        ) -> Result<T> {
            parse_body(&self.authed_bytes(build).await?)
        }

        /// Like [`authed`](Self::authed), returning the raw body.
        pub(super) async fn authed_bytes(&self, build: impl Fn(&reqwest::Client) -> RequestBuilder) -> Result<Vec<u8>> {
            let token = self.session().await?.token;
            let response = build(self.http()).bearer_auth(token).send().await?;
            if response.status() != StatusCode::UNAUTHORIZED {
                return check(response).await;
            }
            self.forget_session().await;
            let token = self.session().await?.token;
            check(build(self.http()).bearer_auth(token).send().await?).await
        }

        /// Fetches a feed signed in, for members-only feeds: the host includes the access
        /// tokens this account needs in the video URLs.
        pub async fn fetch_feed(&self, url: &str) -> Result<crate::feed::Feed> {
            self.check_same_host(url)?;
            Ok(crate::feed::Feed::from_xml(&self.authed_bytes(|http| http.get(url)).await?)?)
        }
    }

    fn is_loopback(url: &Url) -> bool {
        let Some(host) = url.host_str() else { return false };
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    /// Decodes a JSON response, or turns an error response into the matching [`Error`].
    /// Empty bodies (204) decode as `()`.
    pub(super) async fn parse<T: DeserializeOwned>(response: Response) -> Result<T> {
        parse_body(&check(response).await?)
    }

    fn parse_body<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
        let body: &[u8] = if body.is_empty() { b"null" } else { body };
        Ok(serde_json::from_slice(body)?)
    }

    /// The body of a successful response, or the matching [`Error`].
    pub(super) async fn check(response: Response) -> Result<Vec<u8>> {
        let status = response.status();
        let body = response.bytes().await?;
        if status.is_success() {
            return Ok(body.to_vec());
        }
        let message = serde_json::from_slice::<ErrorBody>(&body)
            .map(|b| b.error)
            .unwrap_or_else(|_| status.canonical_reason().unwrap_or("request failed").to_string());
        Err(match status {
            StatusCode::NOT_FOUND => Error::NotFound(message),
            StatusCode::CONFLICT => Error::Conflict(message),
            StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE => Error::Invalid(message),
            StatusCode::UNAUTHORIZED => Error::Unauthorized(message),
            StatusCode::FORBIDDEN => Error::Forbidden(message),
            _ => Error::Invalid(format!("server error ({status}): {message}")),
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::account::tests::sample;

        #[test]
        fn tokens_stay_on_this_host() {
            let client = ApiClient::new("https://a.example/video", sample()).unwrap();
            for ok in ["https://a.example/video", "https://a.example/video/feeds/x.xml", "https://A.example/video/x?y=1"] {
                assert!(client.check_same_host(ok).is_ok(), "{ok}");
            }
            for bad in [
                "https://a.example",
                "https://a.example/other/feeds/x.xml",
                "https://a.example/videos/feeds/x.xml",
                "https://a.example/video/../other/x",
                "https://a.example.evil.test/video/x",
                "https://a.example:8443/video/x",
                "http://a.example/video/x",
                "https://a.example/video@evil.test/x",
            ] {
                assert!(client.check_same_host(bad).is_err(), "{bad}");
            }
            let root = ApiClient::new("https://a.example", sample()).unwrap();
            assert!(root.check_same_host("https://a.example.evil.test/x").is_err());
            assert!(root.check_same_host("https://a.example/x").is_ok());
        }

        #[test]
        fn clients_find_their_host_from_any_url_on_it() {
            for (url, base) in [
                ("https://a.example/feeds/x.xml", "https://a.example"),
                ("https://a.example/video/feeds/x.xml?access=1#v", "https://a.example/video"),
                ("https://a.example/a/b/api/v1/videos/x/comments", "https://a.example/a/b"),
                ("https://a.example/video/api/v1/feeds/x", "https://a.example/video"),
                ("https://a.example:8443/somewhere/else.xml", "https://a.example:8443"),
            ] {
                assert_eq!(ApiClient::for_url(url, sample()).unwrap().base_url(), base, "{url}");
            }
        }

        #[test]
        fn plain_http_only_to_this_machine() {
            for ok in ["https://videos.example", "http://127.0.0.1:8080", "http://localhost:1", "http://[::1]:2"] {
                assert!(ApiClient::new(ok, sample()).is_ok(), "{ok}");
            }
            for bad in ["http://videos.example", "http://192.168.1.5:8080", "ftp://x", "not a url"] {
                assert!(ApiClient::new(bad, sample()).is_err(), "{bad}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorities() {
        assert_eq!(authority_of("https://Videos.Example/path?q"), "videos.example");
        assert_eq!(authority_of("http://127.0.0.1:8080"), "127.0.0.1:8080");
        assert_eq!(authority_of("http://user@host:1/x"), "host:1");
        assert_eq!(authority_of("host.example"), "host.example");
    }

    #[test]
    fn audiences() {
        assert_eq!(audience_of("https://Videos.Example"), "videos.example");
        assert_eq!(audience_of("https://videos.example/"), "videos.example");
        assert_eq!(audience_of("http://127.0.0.1:8080/Video/?q#f"), "127.0.0.1:8080/video");
        assert_eq!(audience_of("https://a.example/x/y/"), "a.example/x/y");
    }

    #[test]
    fn mount_paths() {
        assert_eq!(mount_path("/feeds/x.xml"), "");
        assert_eq!(mount_path("/video/feeds/x.xml"), "/video");
        assert_eq!(mount_path("/video/api/v1/feeds/x"), "/video");
        assert_eq!(mount_path("/feeds/api/v1/health"), "/feeds");
        assert_eq!(mount_path("/rss/x.xml"), "");
        assert_eq!(mount_path(""), "");
    }
}
