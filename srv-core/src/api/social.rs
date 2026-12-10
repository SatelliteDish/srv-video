//! Comments, likes/dislikes and view counts: what viewers do on a host.
//!
//! Feeds link each video to these routes (`srv:comments`, `srv:ratings`, `srv:views`), and
//! clients use the URLs from the feed rather than building them, so other hosts can lay theirs
//! out differently. Logging in (for posting and rating) happens on the same origin, see
//! [`super::auth`].
//!
//! Comments and ratings are signed by the author's key over a message that includes their
//! content ([`comment_message`], [`rating_message`]). The host checks the signature when it
//! receives them and keeps it, so anyone can later check a comment wasn't altered or
//! attributed to the wrong key. A host can still delete or hide things; nothing can stop that.
//!
//! Comments can be replied to, one level deep: a reply names a top-level comment as its
//! `parent`, and the parent is part of what's signed, so a reply can't be moved to another
//! thread. Comments can be liked and disliked too, with the same rules as videos: one rating per
//! account, signed, and replaced when you change it.
//!
//! Names: a comment carries the name it was signed with, but hosts show each key's most
//! recently used name on all of its comments, so renaming yourself renames your old comments.
use serde::{Deserialize, Serialize};

/// `GET`: a video's comments: top-level ones newest first (at most [`MAX_COMMENTS`]), each
/// followed by its replies oldest first. Each has its likes and dislikes (and your rating of
/// it, when logged in). `POST` [`NewComment`]: logged in, as the
/// key that signed it.
pub const COMMENTS: &str = "/api/v1/videos/{id}/comments";
/// `DELETE`: the author, the feed's owner, or an admin.
pub const COMMENT: &str = "/api/v1/comments/{cid}";
/// `PUT` [`RateRequest`] signed for [`Rated::Comment`]: logged in, as the key that signed it.
/// Returns the comment's new [`RatingSummary`].
pub const COMMENT_RATING: &str = "/api/v1/comments/{cid}/rating";
/// `GET` [`RatingSummary`] (`mine` is filled in when logged in). `PUT` [`RateRequest`]: logged
/// in, as the key that signed it.
pub const RATING: &str = "/api/v1/videos/{id}/rating";
/// `GET` [`Views`]. `POST`: count a view, returns the new [`Views`]. No login needed.
pub const VIEWS: &str = "/api/v1/videos/{id}/views";

pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_COMMENT_CHARS: usize = 2000;
pub const MAX_COMMENTS: usize = 500;
/// How far a signed timestamp may be from the host's clock.
pub const MAX_CLOCK_SKEW_SECS: u64 = 5 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vote {
    Like,
    Dislike,
}

impl Vote {
    fn as_str(vote: Option<Self>) -> &'static str {
        match vote {
            Some(Vote::Like) => "like",
            Some(Vote::Dislike) => "dislike",
            None => "none",
        }
    }
}

/// The exact bytes a comment's author signs. `parent` is the comment replied to (empty for a
/// top-level comment). The body goes last, so it may contain newlines; names may not.
pub fn comment_message(
    audience: &str,
    video: &str,
    parent: Option<&str>,
    created_at: u64,
    name: &str,
    body: &str,
) -> String {
    let parent = parent.unwrap_or_default();
    format!("srv-comment-v1\n{audience}\n{video}\n{parent}\n{created_at}\n{name}\n{body}")
}

/// What a rating is of. Each kind signs a different message, so a rating of one can never be
/// passed off as a rating of the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rated<'a> {
    /// A video, by its id (the post's guid).
    Video(&'a str),
    /// A comment, by its id.
    Comment(&'a str),
}

/// The exact bytes a rater signs. `None` clears their rating. `rated_at_ms` is Unix
/// milliseconds; a host only accepts a rating newer than the one it has, so an old signed
/// rating can't be replayed.
pub fn rating_message(audience: &str, target: Rated<'_>, rated_at_ms: u64, vote: Option<Vote>) -> String {
    let (kind, id) = match target {
        Rated::Video(id) => ("srv-rating-v1", id),
        Rated::Comment(id) => ("srv-comment-rating-v1", id),
    };
    format!("{kind}\n{audience}\n{id}\n{rated_at_ms}\n{}", Vote::as_str(vote))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewComment {
    /// SPKI PEM of the author.
    pub public_key: String,
    /// The host's `host[:port]`, as in a login.
    pub audience: String,
    /// The top-level comment this replies to.
    #[serde(default)]
    pub parent: Option<String>,
    pub name: String,
    pub body: String,
    /// Unix seconds.
    pub created_at: u64,
    /// Base64 RSASSA-PSS/SHA-256 signature of [`comment_message`].
    pub signature: String,
}

impl NewComment {
    /// Signs `body` as `account`, under its current name, for `video` on the host at
    /// `audience`.
    pub fn sign(account: &crate::account::Account, audience: &str, video: &str, body: &str) -> Self {
        Self::sign_reply(account, audience, video, None, body)
    }

    /// Like [`sign`](Self::sign), replying to the top-level comment `parent` if given.
    pub fn sign_reply(
        account: &crate::account::Account,
        audience: &str,
        video: &str,
        parent: Option<&str>,
        body: &str,
    ) -> Self {
        let (name, body) = (account.display_name().trim().to_string(), body.trim().to_string());
        let created_at = crate::unix_now();
        let signature = account.sign(comment_message(audience, video, parent, created_at, &name, &body).as_bytes());
        Self {
            public_key: crate::account::public_key_to_pem(&account.public_key()),
            audience: audience.to_string(),
            parent: parent.map(str::to_string),
            name,
            body,
            created_at,
            signature,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub video: String,
    /// The top-level comment this replies to.
    #[serde(default)]
    pub parent: Option<String>,
    /// Fingerprint of the author's key.
    pub author: String,
    /// The author's current name on this host.
    pub name: String,
    /// The name the comment was signed with; with the fields below, enough to check the
    /// signature.
    pub signed_name: String,
    pub body: String,
    pub created_at: u64,
    pub audience: String,
    pub public_key: String,
    pub signature: String,
    /// Its likes and dislikes, with yours when listed while logged in.
    #[serde(default)]
    pub rating: RatingSummary,
}

impl Comment {
    /// Whether the signature matches the comment's content and author.
    pub fn verify(&self) -> bool {
        let Ok(key) = crate::account::public_key_from_pem(&self.public_key) else { return false };
        let message = comment_message(
            &self.audience,
            &self.video,
            self.parent.as_deref(),
            self.created_at,
            &self.signed_name,
            &self.body,
        );
        crate::account::fingerprint(&key) == self.author && crate::account::verify(&key, message.as_bytes(), &self.signature)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RateRequest {
    pub public_key: String,
    pub audience: String,
    /// `None` clears your rating.
    pub vote: Option<Vote>,
    /// Unix milliseconds.
    pub rated_at_ms: u64,
    /// Base64 signature of [`rating_message`].
    pub signature: String,
}

impl RateRequest {
    pub fn sign(account: &crate::account::Account, audience: &str, target: Rated<'_>, vote: Option<Vote>) -> Self {
        let rated_at_ms = crate::unix_now_ms();
        Self {
            public_key: crate::account::public_key_to_pem(&account.public_key()),
            audience: audience.to_string(),
            vote,
            rated_at_ms,
            signature: account.sign(rating_message(audience, target, rated_at_ms, vote).as_bytes()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RatingSummary {
    pub likes: u64,
    pub dislikes: u64,
    /// Your rating, when asked while logged in.
    #[serde(default)]
    pub mine: Option<Vote>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Views {
    pub views: u64,
}

#[cfg(feature = "client")]
mod client {
    use super::*;
    use crate::{Error, Result, account::Account, api::{ApiClient, audience_of, client::parse}};
    use std::sync::OnceLock;

    /// For the calls that need no account.
    fn http() -> &'static reqwest::Client {
        static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
        HTTP.get_or_init(reqwest::Client::new)
    }

    /// Feed URLs are untrusted: only web URLs are requested.
    fn check_web(url: &str) -> Result<()> {
        if url.starts_with("https://") || url.starts_with("http://") {
            Ok(())
        } else {
            Err(Error::Invalid(format!("not a web URL: {url}")))
        }
    }

    pub async fn fetch_comments(comment_url: &str) -> Result<Vec<Comment>> {
        check_web(comment_url)?;
        parse(http().get(comment_url).send().await?).await
    }

    /// Likes and dislikes, without yours (see [`ApiClient::my_rating`]).
    pub async fn fetch_rating(rating_url: &str) -> Result<RatingSummary> {
        check_web(rating_url)?;
        parse(http().get(rating_url).send().await?).await
    }

    pub async fn fetch_views(views_url: &str) -> Result<Views> {
        check_web(views_url)?;
        parse(http().get(views_url).send().await?).await
    }

    /// Counts a view, returning the new total.
    pub async fn record_view(views_url: &str) -> Result<Views> {
        check_web(views_url)?;
        parse(http().post(views_url).send().await?).await
    }

    impl ApiClient {
        /// A client for the host serving `url` (e.g. a comment URL from a feed).
        pub fn for_url(url: &str, account: Account) -> Result<Self> {
            let parsed = reqwest::Url::parse(url).map_err(|e| Error::Invalid(format!("invalid URL: {e}")))?;
            let base = format!("{}{}", parsed.origin().ascii_serialization(), crate::api::mount_path(parsed.path()));
            Self::new(&base, account)
        }

        /// Authed calls only go to this client's host, so a feed can't send your token elsewhere.
        pub(crate) fn check_same_host(&self, url: &str) -> Result<()> {
            let base = self.base_url();
            let refused = || Error::Invalid(format!("{url} isn't on {base}"));
            // Compared once parsed, as that's where the request would really go: `..` is gone, and
            // a lookalike such as `https://host@evil.test` has shown its real host.
            let parsed = reqwest::Url::parse(url).map_err(|_| refused())?;
            let target = format!("{}{}", parsed.origin().ascii_serialization(), parsed.path());
            match target.strip_prefix(base) {
                Some(rest) if rest.is_empty() || rest.starts_with('/') => Ok(()),
                _ => Err(refused()),
            }
        }

        fn audience(&self) -> String {
            audience_of(self.base_url())
        }

        /// Posts `body` under this account's current name, as a reply to the top-level comment
        /// `parent` if given. `video` is the post's guid.
        pub async fn post_comment(&self, comment_url: &str, video: &str, parent: Option<&str>, body: &str) -> Result<Comment> {
            self.check_same_host(comment_url)?;
            let comment = NewComment::sign_reply(self.account(), &self.audience(), video, parent, body);
            self.authed(|http| http.post(comment_url).json(&comment)).await
        }

        /// A video's comments, with your rating of each.
        pub async fn my_comments(&self, comment_url: &str) -> Result<Vec<Comment>> {
            self.check_same_host(comment_url)?;
            self.authed(|http| http.get(comment_url)).await
        }

        /// Sets (or with `None`, clears) your rating of a comment on this host.
        pub async fn rate_comment(&self, id: &str, vote: Option<Vote>) -> Result<RatingSummary> {
            let url = self.url(&super::super::path(COMMENT_RATING, "{cid}", id));
            let request = RateRequest::sign(self.account(), &self.audience(), Rated::Comment(id), vote);
            self.authed(|http| http.put(&url).json(&request)).await
        }

        pub async fn delete_comment(&self, id: &str) -> Result<()> {
            let url = self.url(&super::super::path(COMMENT, "{cid}", id));
            self.authed(|http| http.delete(&url)).await
        }

        /// Likes and dislikes, with yours.
        pub async fn my_rating(&self, rating_url: &str) -> Result<RatingSummary> {
            self.check_same_host(rating_url)?;
            self.authed(|http| http.get(rating_url)).await
        }

        /// Sets (or with `None`, clears) your rating, replacing any earlier one.
        pub async fn rate(&self, rating_url: &str, video: &str, vote: Option<Vote>) -> Result<RatingSummary> {
            self.check_same_host(rating_url)?;
            let request = RateRequest::sign(self.account(), &self.audience(), Rated::Video(video), vote);
            self.authed(|http| http.put(rating_url).json(&request)).await
        }
    }
}

#[cfg(feature = "client")]
pub use client::{fetch_comments, fetch_rating, fetch_views, record_view};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::tests::sample;

    #[test]
    fn signed_comments_verify_until_changed() {
        let account = crate::account::tests::sample_named("me");
        let new = NewComment::sign(&account, "videos.example", "vid1", "  hello\nworld ");
        assert_eq!((new.name.as_str(), new.body.as_str()), ("me", "hello\nworld"));
        let comment = Comment {
            id: "c".into(),
            video: "vid1".into(),
            parent: None,
            author: account.fingerprint(),
            name: "me".into(),
            signed_name: new.name,
            body: new.body,
            created_at: new.created_at,
            audience: new.audience,
            public_key: new.public_key,
            signature: new.signature,
            rating: RatingSummary::default(),
        };
        assert!(comment.verify());
        assert!(!Comment { body: "hello world".into(), ..comment.clone() }.verify());
        assert!(!Comment { signed_name: "you".into(), ..comment.clone() }.verify());
        assert!(!Comment { video: "vid2".into(), ..comment.clone() }.verify());
        assert!(!Comment { parent: Some("other".into()), ..comment.clone() }.verify());
        assert!(!Comment { author: sample().fingerprint(), ..comment }.verify());
    }

    #[test]
    fn votes_serialize_lowercase() {
        assert_eq!(serde_json::to_string(&Some(Vote::Like)).unwrap(), "\"like\"");
        assert_eq!(rating_message("a", Rated::Video("v"), 1, None), "srv-rating-v1\na\nv\n1\nnone");
        assert_eq!(rating_message("a", Rated::Comment("c"), 1, Some(Vote::Like)), "srv-comment-rating-v1\na\nc\n1\nlike");
    }
}
