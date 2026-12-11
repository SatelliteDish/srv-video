//! Comments, ratings and view counts for this host's videos. The protocol (and what the
//! signatures cover) is described in `api::social`.
use nanoid::nanoid;
use super::sql::{self, BATCH_ROWS, Optional as _, Row, params, repeat_until_done};
use std::collections::HashMap;

use super::{
    Host,
    access::Visibility,
    feed_store::{self, FeedInfo},
    video,
};
use crate::{
    Error, Result, account,
    api::social::{
        Comment, MAX_CLOCK_SKEW_SECS, MAX_COMMENT_CHARS, MAX_COMMENTS, MAX_NAME_CHARS, NewComment, RateRequest,
        Rated, RatingSummary, Views, Vote, comment_message, rating_message,
    },
    unix_now, unix_now_ms,
};

pub(super) const SCHEMA_V1: &str = "
    -- Everyone who has commented here, under the last name they used.
    CREATE TABLE commenters (
        fingerprint TEXT PRIMARY KEY,
        public_key  TEXT NOT NULL,     -- SPKI PEM
        name        TEXT NOT NULL,
        name_at     INTEGER NOT NULL   -- created_at of the comment that set the name
    );
    CREATE TABLE comments (
        id          TEXT PRIMARY KEY,
        video       TEXT NOT NULL REFERENCES videos (id) ON DELETE CASCADE,
        author      TEXT NOT NULL REFERENCES commenters (fingerprint),
        signed_name TEXT NOT NULL,
        body        TEXT NOT NULL,
        audience    TEXT NOT NULL,
        created_at  INTEGER NOT NULL,
        signature   TEXT NOT NULL UNIQUE  -- so a comment can't be replayed
    );
    CREATE INDEX comments_by_video ON comments (video, created_at);
    -- One row per rater per video. A cleared rating keeps its row (vote NULL), so its
    -- timestamp still blocks replays of older ratings.
    CREATE TABLE ratings (
        video       TEXT NOT NULL REFERENCES videos (id) ON DELETE CASCADE,
        rater       TEXT NOT NULL,     -- fingerprint
        vote        INTEGER,           -- 1 like, -1 dislike, NULL cleared
        rated_at_ms INTEGER NOT NULL,
        audience    TEXT NOT NULL,
        public_key  TEXT NOT NULL,
        signature   TEXT NOT NULL,
        PRIMARY KEY (video, rater)
    );
    ALTER TABLE videos ADD COLUMN views INTEGER NOT NULL DEFAULT 0;
";

/// When the host received a comment, as those in the same second still have an order.
pub(super) const SCHEMA_V3: &str = "
    ALTER TABLE comments ADD COLUMN added_at INTEGER NOT NULL DEFAULT 0;
";

/// Comment ratings and replies. (Also created a `followers` table, since dropped.)
pub(super) const SCHEMA_V2: &str = "
    -- Like `ratings`, for comments.
    CREATE TABLE comment_ratings (
        comment     TEXT NOT NULL REFERENCES comments (id) ON DELETE CASCADE,
        rater       TEXT NOT NULL,
        vote        INTEGER,
        rated_at_ms INTEGER NOT NULL,
        audience    TEXT NOT NULL,
        public_key  TEXT NOT NULL,
        signature   TEXT NOT NULL,
        PRIMARY KEY (comment, rater)
    );
    -- The top-level comment a reply belongs to. Deleting it deletes its replies.
    ALTER TABLE comments ADD COLUMN parent TEXT REFERENCES comments (id) ON DELETE CASCADE;
    CREATE INDEX comments_by_parent ON comments (parent);
    -- One row per follower per feed. Only a hash of the token is kept.
    CREATE TABLE followers (
        feed        TEXT NOT NULL REFERENCES feeds (slug) ON DELETE CASCADE,
        token_hash  TEXT NOT NULL,
        followed_at INTEGER NOT NULL,
        PRIMARY KEY (feed, token_hash)
    );
";

fn invalid(message: &str) -> Error {
    Error::Invalid(message.to_string())
}

fn check_audience(audience: &str, audiences: &[String]) -> Result<()> {
    if audiences.iter().any(|a| a.eq_ignore_ascii_case(audience)) {
        Ok(())
    } else {
        Err(invalid("this was signed for a different host"))
    }
}

fn check_clock(at_secs: u64) -> Result<()> {
    if at_secs.abs_diff(unix_now()) > MAX_CLOCK_SKEW_SECS {
        return Err(invalid("the timestamp is too far from this host's clock; check your computer's time"));
    }
    Ok(())
}

fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control);
    if ok { Ok(()) } else { Err(Error::Invalid(format!("names must be 1-{MAX_NAME_CHARS} characters, on one line"))) }
}

fn check_body(body: &str) -> Result<()> {
    if body.trim().is_empty() {
        return Err(invalid("a comment can't be empty"));
    }
    if body.chars().count() > MAX_COMMENT_CHARS {
        return Err(Error::Invalid(format!("comments are limited to {MAX_COMMENT_CHARS} characters")));
    }
    if body.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(invalid("comments can't contain control characters"));
    }
    Ok(())
}

/// Checks `signature` over `message` by `public_key`, returning the key's fingerprint.
fn verify(public_key: &str, message: &str, signature: &str) -> Result<String> {
    let key = account::public_key_from_pem(public_key)?;
    if !account::verify(&key, message.as_bytes(), signature) {
        return Err(invalid("the signature doesn't match"));
    }
    Ok(account::fingerprint(&key))
}

/// Who signed `comment`, if it's valid for `video` on a host answering to `audiences`.
/// Checks everything except the video existing.
pub fn verify_comment(video: &str, comment: &NewComment, audiences: &[String]) -> Result<String> {
    let NewComment { public_key, audience, parent, name, body, created_at, signature } = comment;
    check_audience(audience, audiences)?;
    check_name(name)?;
    check_body(body)?;
    check_clock(*created_at)?;
    verify(public_key, &comment_message(audience, video, parent.as_deref(), *created_at, name, body), signature)
}

/// Stores a comment, and makes its name the author's name on all their comments here.
pub fn add_comment(host: &Host, video: &str, comment: &NewComment, audiences: &[String]) -> Result<Comment> {
    video::require(host, video)?;
    let author = verify_comment(video, comment, audiences)?;
    if let Some(parent) = &comment.parent {
        let parent = get_comment(host, parent)?.ok_or_else(|| Error::NotFound(format!("comment \"{parent}\"")))?;
        if parent.video != video {
            return Err(invalid("that comment is on a different video"));
        }
        if parent.parent.is_some() {
            return Err(invalid("replies go to the top-level comment of a thread, not to another reply"));
        }
    }
    let id = nanoid!(12);

    host.db.transaction(|tx| {
        tx.execute(
            "INSERT INTO commenters (fingerprint, public_key, name, name_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (fingerprint) DO UPDATE SET name = excluded.name, name_at = excluded.name_at
             WHERE excluded.name_at >= commenters.name_at",
            params![author, comment.public_key, comment.name, comment.created_at],
        )?;
        let inserted = tx.execute(
            "INSERT INTO comments (id, video, parent, author, signed_name, body, audience, created_at, signature, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT (signature) DO NOTHING",
            params![
                id,
                video,
                comment.parent,
                author,
                comment.name,
                comment.body,
                comment.audience,
                comment.created_at,
                comment.signature,
                unix_now_ms()
            ],
        )?;
        if inserted == 0 {
            return Err(Error::Conflict("this comment was already posted".into()));
        }
        Ok::<_, Error>(())
    })?;
    get_comment(host, &id)?.ok_or_else(|| Error::NotFound(format!("comment \"{id}\"")))
}

const COMMENT_SELECT: &str = "
    SELECT c.id, c.video, c.author, m.name, c.signed_name, c.body, c.created_at, c.audience, m.public_key, c.signature,
        c.parent
    FROM comments c JOIN commenters m ON m.fingerprint = c.author";

fn comment_from_row(row: &Row) -> sql::Result<Comment> {
    Ok(Comment {
        id: row.get(0)?,
        video: row.get(1)?,
        author: row.get(2)?,
        name: row.get(3)?,
        signed_name: row.get(4)?,
        body: row.get(5)?,
        created_at: row.get(6)?,
        audience: row.get(7)?,
        public_key: row.get(8)?,
        signature: row.get(9)?,
        parent: row.get(10)?,
        rating: RatingSummary::default(),
    })
}

/// The comment, without its ratings (see [`list_comments`]).
pub fn get_comment(host: &Host, id: &str) -> Result<Option<Comment>> {
    Ok(host.db.query_row(&format!("{COMMENT_SELECT} WHERE c.id = ?1"), [id], comment_from_row).optional()?)
}

/// Who can be seen on the feed `video` belongs to (see `access::Visibility`).
fn visibility_of_video(host: &Host, video: &str) -> Result<Visibility> {
    let feed: FeedInfo = feed_store::require(host, &video::require(host, video)?.feed)?;
    Visibility::of(host, feed)
}

/// Adds up `(rater, vote)` rows, counting only raters `visibility` shows. `rater`'s own vote
/// is always reported back to them.
fn tally(host: &Host, rows: impl IntoIterator<Item = (String, i64)>, visibility: &Visibility, rater: Option<&str>) -> RatingSummary {
    let mut summary = RatingSummary::default();
    for (who, vote) in rows {
        if rater == Some(who.as_str()) {
            summary.mine = Some(vote_from_db(vote));
        }
        if visibility.shows(host, &who) {
            match vote_from_db(vote) {
                Vote::Like => summary.likes += 1,
                Vote::Dislike => summary.dislikes += 1,
            }
        }
    }
    summary
}

/// Top-level comments newest first (at most [`MAX_COMMENTS`]), each followed by its replies
/// oldest first, with their ratings and `rater`'s own rating of each if given.
///
/// Comments and ratings by accounts the feed hides (blocked, or not on a members-only
/// feed's list) are left out; a hidden comment takes its replies with it.
pub fn list_comments(host: &Host, video: &str, rater: Option<&str>) -> Result<Vec<Comment>> {
    let visibility = visibility_of_video(host, video)?;
    let top: Vec<Comment> = host
        .db
        .prepare(&format!(
            "{COMMENT_SELECT} WHERE c.video = ?1 AND c.parent IS NULL ORDER BY c.created_at DESC, c.added_at DESC, c.id DESC LIMIT ?2"
        ))?
        .query_map(params![video, MAX_COMMENTS], comment_from_row)?
        .collect::<sql::Result<_>>()?;
    let mut replies: HashMap<String, Vec<Comment>> = HashMap::new();
    let mut stmt = host
        .db
        .prepare(&format!("{COMMENT_SELECT} WHERE c.video = ?1 AND c.parent IS NOT NULL ORDER BY c.created_at, c.added_at, c.id"))?;
    for reply in stmt.query_map([video], comment_from_row)? {
        let reply = reply?;
        if visibility.shows(host, &reply.author) {
            replies.entry(reply.parent.clone().unwrap_or_default()).or_default().push(reply);
        }
    }
    let mut comments = Vec::new();
    for comment in top.into_iter().filter(|c| visibility.shows(host, &c.author)) {
        let thread = replies.remove(&comment.id).unwrap_or_default();
        comments.push(comment);
        comments.extend(thread);
    }

    let mut votes: HashMap<String, Vec<(String, i64)>> = HashMap::new();
    let mut stmt = host.db.prepare(
        "SELECT r.comment, r.rater, r.vote FROM comment_ratings r JOIN comments c ON c.id = r.comment
         WHERE c.video = ?1 AND r.vote IS NOT NULL",
    )?;
    for row in stmt.query_map([video], |row| Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?)))? {
        let (comment, who, vote) = row?;
        votes.entry(comment).or_default().push((who, vote));
    }
    for comment in &mut comments {
        comment.rating = tally(host, votes.remove(&comment.id).unwrap_or_default(), &visibility, rater);
    }
    Ok(comments)
}

pub fn delete_comment(host: &Host, id: &str) -> Result<()> {
    // Asked first, as a reply is already gone by the time its own row would be deleted.
    if get_comment(host, id)?.is_none() {
        return Err(Error::NotFound(format!("comment \"{id}\"")));
    }
    remove_comment_rows(host, "c.id = ?1 OR c.parent = ?1", id)?;
    host.db.execute("DELETE FROM comments WHERE id = ?1", [id])?;
    Ok(())
}

fn vote_to_db(vote: Option<Vote>) -> Option<i64> {
    vote.map(|v| match v {
        Vote::Like => 1,
        Vote::Dislike => -1,
    })
}

fn vote_from_db(vote: i64) -> Vote {
    if vote > 0 { Vote::Like } else { Vote::Dislike }
}

/// Where each kind of rating is kept: the table, its id column, and the id.
fn rating_table(target: Rated<'_>) -> (&'static str, &'static str, &str) {
    match target {
        Rated::Video(id) => ("ratings", "video", id),
        Rated::Comment(id) => ("comment_ratings", "comment", id),
    }
}

/// Who signed `rating`, if it's valid for `target` on a host answering to `audiences`.
pub fn verify_rating(target: Rated<'_>, rating: &RateRequest, audiences: &[String]) -> Result<String> {
    let RateRequest { public_key, audience, vote, rated_at_ms, signature } = rating;
    check_audience(audience, audiences)?;
    check_clock(rated_at_ms / 1000)?;
    verify(public_key, &rating_message(audience, target, *rated_at_ms, *vote), signature)
}

/// Verifies and stores a rating, replacing the signer's earlier one of the same thing.
/// Returns the signer's fingerprint. The target must exist.
fn store_rating(host: &Host, target: Rated<'_>, rating: &RateRequest, audiences: &[String]) -> Result<String> {
    let rater = verify_rating(target, rating, audiences)?;
    let (table, column, id) = rating_table(target);
    let changed = host.db.execute(
        &format!(
            "INSERT INTO {table} ({column}, rater, vote, rated_at_ms, audience, public_key, signature)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT ({column}, rater) DO UPDATE SET vote = excluded.vote, rated_at_ms = excluded.rated_at_ms,
                 audience = excluded.audience, public_key = excluded.public_key, signature = excluded.signature
             WHERE excluded.rated_at_ms > {table}.rated_at_ms"
        ),
        params![id, rater, vote_to_db(rating.vote), rating.rated_at_ms, rating.audience, rating.public_key, rating.signature],
    )?;
    if changed == 0 {
        return Err(Error::Conflict("a newer rating from you is already recorded".into()));
    }
    Ok(rater)
}

/// Likes and dislikes of `target` from accounts the feed shows, plus `rater`'s own if given.
fn summary(host: &Host, target: Rated<'_>, rater: Option<&str>) -> Result<RatingSummary> {
    let video = match target {
        Rated::Video(id) => id.to_string(),
        Rated::Comment(id) => get_comment(host, id)?.ok_or_else(|| Error::NotFound(format!("comment \"{id}\"")))?.video,
    };
    let visibility = visibility_of_video(host, &video)?;
    let (table, column, id) = rating_table(target);
    let rows: Vec<(String, i64)> = host
        .db
        .prepare(&format!("SELECT rater, vote FROM {table} WHERE {column} = ?1 AND vote IS NOT NULL"))?
        .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<sql::Result<_>>()?;
    Ok(tally(host, rows, &visibility, rater))
}

/// Sets the signer's rating of `video`, replacing their earlier one. Returns the new summary,
/// with theirs.
pub fn rate(host: &Host, video: &str, rating: &RateRequest, audiences: &[String]) -> Result<RatingSummary> {
    video::require(host, video)?;
    let rater = store_rating(host, Rated::Video(video), rating, audiences)?;
    summary(host, Rated::Video(video), Some(&rater))
}

/// Likes and dislikes of `video`, plus `rater`'s own if given.
pub fn rating_summary(host: &Host, video: &str, rater: Option<&str>) -> Result<RatingSummary> {
    video::require(host, video)?;
    summary(host, Rated::Video(video), rater)
}

/// Like [`rate`], for a comment.
pub fn rate_comment(host: &Host, comment: &str, rating: &RateRequest, audiences: &[String]) -> Result<RatingSummary> {
    if get_comment(host, comment)?.is_none() {
        return Err(Error::NotFound(format!("comment \"{comment}\"")));
    }
    let rater = store_rating(host, Rated::Comment(comment), rating, audiences)?;
    summary(host, Rated::Comment(comment), Some(&rater))
}

/// Counts one view.
pub fn record_view(host: &Host, video: &str) -> Result<Views> {
    if host.db.execute("UPDATE videos SET views = views + 1 WHERE id = ?1", [video])? == 0 {
        return Err(Error::NotFound(format!("video \"{video}\"")));
    }
    views(host, video)
}

pub fn views(host: &Host, video: &str) -> Result<Views> {
    let views = host
        .db
        .query_row("SELECT views FROM videos WHERE id = ?1", [video], |row| row.get(0))
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("video \"{video}\"")))?;
    Ok(Views { views })
}

/// Removes the ratings of comments matching `filter`, then any replies among them.
fn remove_comment_rows(host: &Host, filter: &str, value: &str) -> Result<()> {
    repeat_until_done(
        &host.db,
        &format!(
            "DELETE FROM comment_ratings WHERE (comment, rater) IN
             (SELECT r.comment, r.rater FROM comment_ratings r JOIN comments c ON c.id = r.comment WHERE {filter} LIMIT {BATCH_ROWS})"
        ),
        params![value],
    )?;
    repeat_until_done(
        &host.db,
        &format!("DELETE FROM comments WHERE id IN (SELECT c.id FROM comments c WHERE ({filter}) AND c.parent IS NOT NULL LIMIT {BATCH_ROWS})"),
        params![value],
    )?;
    Ok(())
}

/// Removes everything viewers have left on a video, before the video itself goes.
pub(super) fn remove_for_video(host: &Host, video: &str) -> Result<()> {
    remove_comment_rows(host, "c.video = ?1", video)?;
    repeat_until_done(&host.db, &format!("DELETE FROM comments WHERE id IN (SELECT id FROM comments WHERE video = ?1 LIMIT {BATCH_ROWS})"), params![video])?;
    repeat_until_done(&host.db, &format!("DELETE FROM ratings WHERE (video, rater) IN (SELECT video, rater FROM ratings WHERE video = ?1 LIMIT {BATCH_ROWS})"), params![video])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        account::{Account, tests::sample},
        host::{feed_store, feed_store::tests::fields},
    };

    const AUDIENCE: &str = "host.example";

    fn audiences() -> Vec<String> {
        vec![AUDIENCE.to_string()]
    }

    fn named(name: &str) -> Account {
        crate::account::tests::sample_named(name)
    }

    /// A host with one feed and the given videos.
    fn host_with_videos(ids: &[&str]) -> (Host, tempfile::TempDir) {
        let (host, dir) = Host::for_test();
        feed_store::create(&host, "cats", &sample().public_key(), fields("Cats")).unwrap();
        let meta = serde_json::to_string(&crate::feed::VideoMetadata { title: "t".into(), ..Default::default() }).unwrap();
        for id in ids {
            host.db
                .execute(
                    "INSERT INTO videos (id, feed, meta, file, mime, size, created_at)
                     VALUES (?1, 'cats', ?2, 'x', 'video/mp4', 0, 0)",
                    [*id, meta.as_str()],
                )
                .unwrap();
        }
        (host, dir)
    }

    fn comment(host: &Host, who: &Account, video: &str, body: &str) -> Result<Comment> {
        add_comment(host, video, &NewComment::sign(who, AUDIENCE, video, body), &audiences())
    }

    #[test]
    fn comments_are_stored_and_verifiable() {
        let (host, _dir) = host_with_videos(&["v1"]);
        let alice = named("Alice");
        let posted = comment(&host, &alice, "v1", "first!").unwrap();
        assert_eq!((posted.name.as_str(), posted.author.as_str()), ("Alice", alice.fingerprint().as_str()));
        assert!(posted.verify());
        assert_eq!(list_comments(&host, "v1", None).unwrap(), vec![posted]);
        assert!(matches!(comment(&host, &alice, "nope", "hi"), Err(Error::NotFound(_))));
    }

    #[test]
    fn tampered_comments_are_rejected() {
        let (host, _dir) = host_with_videos(&["v1", "v2"]);
        let alice = named("Alice");
        let good = NewComment::sign(&alice, AUDIENCE, "v1", "hello");
        let rejects = |c: NewComment, video: &str| assert!(matches!(add_comment(&host, video, &c, &audiences()), Err(Error::Invalid(_))));

        rejects(NewComment { body: "goodbye".into(), ..good.clone() }, "v1");
        rejects(NewComment { name: "Bob".into(), ..good.clone() }, "v1");
        rejects(NewComment { public_key: account::public_key_to_pem(&sample().public_key()), ..good.clone() }, "v1");
        rejects(good.clone(), "v2"); // signed for another video
        rejects(NewComment::sign(&alice, "evil.example", "v1", "hello"), "v1");
        rejects(NewComment::sign(&alice, AUDIENCE, "v1", "   "), "v1");
        rejects(NewComment::sign(&named("two\nlines"), AUDIENCE, "v1", "hi"), "v1");

        add_comment(&host, "v1", &good, &audiences()).unwrap();
        assert!(matches!(add_comment(&host, "v1", &good, &audiences()), Err(Error::Conflict(_))));
    }

    #[test]
    fn a_new_name_renames_old_comments_everywhere_on_the_host() {
        let (host, _dir) = host_with_videos(&["v1", "v2"]);
        let mut alice = named("Alice");
        let first = comment(&host, &alice, "v1", "one").unwrap();
        alice.username = Some("Alicia".into());
        comment(&host, &alice, "v2", "two").unwrap();

        let old = get_comment(&host, &first.id).unwrap().unwrap();
        assert_eq!((old.name.as_str(), old.signed_name.as_str()), ("Alicia", "Alice"));
        assert!(old.verify(), "still verifiable under the name it was signed with");
        // Other people keep their names.
        let bob = comment(&host, &named("Bob"), "v1", "hey").unwrap();
        assert_eq!(bob.name, "Bob");
    }

    #[test]
    fn anonymous_comments() {
        let (host, _dir) = host_with_videos(&["v1"]);
        assert_eq!(comment(&host, &sample(), "v1", "hi").unwrap().name, "Anonymous");
    }

    #[test]
    fn deleting_comments() {
        let (host, _dir) = host_with_videos(&["v1"]);
        let c = comment(&host, &named("A"), "v1", "hi").unwrap();
        delete_comment(&host, &c.id).unwrap();
        assert!(list_comments(&host, "v1", None).unwrap().is_empty());
        assert!(matches!(delete_comment(&host, &c.id), Err(Error::NotFound(_))));
    }

    fn vote(host: &Host, who: &Account, video: &str, v: Option<Vote>) -> Result<RatingSummary> {
        // Ratings within the same millisecond would be refused as stale.
        std::thread::sleep(std::time::Duration::from_millis(2));
        rate(host, video, &RateRequest::sign(who, AUDIENCE, Rated::Video(video), v), &audiences())
    }

    #[test]
    fn one_rating_per_account() {
        let (host, _dir) = host_with_videos(&["v1"]);
        let (alice, bob) = (sample(), sample());

        let s = vote(&host, &alice, "v1", Some(Vote::Like)).unwrap();
        assert_eq!((s.likes, s.dislikes, s.mine), (1, 0, Some(Vote::Like)));
        let s = vote(&host, &alice, "v1", Some(Vote::Like)).unwrap();
        assert_eq!((s.likes, s.dislikes), (1, 0), "no double counting");
        let s = vote(&host, &alice, "v1", Some(Vote::Dislike)).unwrap();
        assert_eq!((s.likes, s.dislikes, s.mine), (0, 1, Some(Vote::Dislike)));
        let s = vote(&host, &bob, "v1", Some(Vote::Like)).unwrap();
        assert_eq!((s.likes, s.dislikes, s.mine), (1, 1, Some(Vote::Like)));

        let s = vote(&host, &alice, "v1", None).unwrap();
        assert_eq!((s.likes, s.dislikes, s.mine), (1, 0, None));
        assert_eq!(rating_summary(&host, "v1", None).unwrap(), RatingSummary { likes: 1, dislikes: 0, mine: None });
        assert_eq!(rating_summary(&host, "v1", Some(&bob.fingerprint())).unwrap().mine, Some(Vote::Like));
    }

    #[test]
    fn old_or_forged_ratings_are_rejected() {
        let (host, _dir) = host_with_videos(&["v1"]);
        let alice = sample();
        let old_like = RateRequest::sign(&alice, AUDIENCE, Rated::Video("v1"), Some(Vote::Like));
        vote(&host, &alice, "v1", Some(Vote::Dislike)).unwrap();
        assert!(matches!(rate(&host, "v1", &old_like, &audiences()), Err(Error::Conflict(_))));

        let forged = RateRequest { vote: Some(Vote::Like), ..RateRequest::sign(&alice, AUDIENCE, Rated::Video("v1"), Some(Vote::Dislike)) };
        assert!(matches!(rate(&host, "v1", &forged, &audiences()), Err(Error::Invalid(_))));
        assert_eq!(rating_summary(&host, "v1", Some(&alice.fingerprint())).unwrap().mine, Some(Vote::Dislike));
    }

    #[test]
    fn views_count_up() {
        let (host, _dir) = host_with_videos(&["v1"]);
        assert_eq!(views(&host, "v1").unwrap().views, 0);
        record_view(&host, "v1").unwrap();
        assert_eq!(record_view(&host, "v1").unwrap().views, 2);
        assert!(matches!(record_view(&host, "nope"), Err(Error::NotFound(_))));
    }

    #[test]
    fn deleting_a_video_removes_its_comments_and_ratings() {
        let (host, _dir) = host_with_videos(&["v1"]);
        let c = comment(&host, &named("A"), "v1", "hi").unwrap();
        vote(&host, &sample(), "v1", Some(Vote::Like)).unwrap();
        vote_comment(&host, &sample(), &c.id, Some(Vote::Like)).unwrap();
        crate::host::video::remove(&host, "v1").unwrap();
        let count = |table: &str| host.db.query_row(&format!("SELECT COUNT(*) FROM {table}"), params![], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((count("comments"), count("ratings"), count("comment_ratings")), (0, 0, 0));
    }

    fn vote_comment(host: &Host, who: &Account, id: &str, v: Option<Vote>) -> Result<RatingSummary> {
        std::thread::sleep(std::time::Duration::from_millis(2));
        rate_comment(host, id, &RateRequest::sign(who, AUDIENCE, Rated::Comment(id), v), &audiences())
    }

    #[test]
    fn comments_have_their_own_ratings() {
        let (host, _dir) = host_with_videos(&["v1"]);
        let (alice, bob) = (named("Alice"), sample());
        let first = comment(&host, &alice, "v1", "one").unwrap();
        let second = comment(&host, &alice, "v1", "two").unwrap();
        assert_eq!(first.rating, RatingSummary::default());

        let s = vote_comment(&host, &bob, &first.id, Some(Vote::Like)).unwrap();
        assert_eq!((s.likes, s.dislikes, s.mine), (1, 0, Some(Vote::Like)));
        let s = vote_comment(&host, &bob, &first.id, Some(Vote::Dislike)).unwrap();
        assert_eq!((s.likes, s.dislikes), (0, 1), "replaced, not added");
        vote_comment(&host, &alice, &first.id, Some(Vote::Dislike)).unwrap();

        // Listed with counts, and the asker's own rating.
        let listed = list_comments(&host, "v1", Some(&bob.fingerprint())).unwrap();
        let find = |id: &str| listed.iter().find(|c| c.id == id).unwrap().rating.clone();
        assert_eq!(find(&first.id), RatingSummary { likes: 0, dislikes: 2, mine: Some(Vote::Dislike) });
        assert_eq!(find(&second.id), RatingSummary::default());
        let anonymous = list_comments(&host, "v1", None).unwrap();
        assert!(anonymous.iter().all(|c| c.rating.mine.is_none()));

        // Comment and video ratings are separate, and can't stand in for each other.
        assert_eq!(rating_summary(&host, "v1", None).unwrap(), RatingSummary::default());
        let for_video = RateRequest::sign(&bob, AUDIENCE, Rated::Video(&second.id), Some(Vote::Like));
        assert!(matches!(rate_comment(&host, &second.id, &for_video, &audiences()), Err(Error::Invalid(_))));
        assert!(matches!(vote_comment(&host, &bob, "nope", Some(Vote::Like)), Err(Error::NotFound(_))));

        // Deleting the comment deletes its ratings.
        delete_comment(&host, &first.id).unwrap();
        let left: i64 = host.db.query_row("SELECT COUNT(*) FROM comment_ratings", params![], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }

    fn reply(host: &Host, who: &Account, video: &str, parent: &str, body: &str) -> Result<Comment> {
        add_comment(host, video, &NewComment::sign_reply(who, AUDIENCE, video, Some(parent), body), &audiences())
    }

    #[test]
    fn replies_are_threaded_one_level_deep() {
        let (host, _dir) = host_with_videos(&["v1", "v2"]);
        let (alice, bob) = (named("Alice"), named("Bob"));
        let older = comment(&host, &alice, "v1", "older").unwrap();
        let r1 = reply(&host, &bob, "v1", &older.id, "first reply").unwrap();
        let newer = comment(&host, &bob, "v1", "newer").unwrap();
        let r2 = reply(&host, &alice, "v1", &older.id, "second reply").unwrap();
        assert_eq!(r1.parent.as_deref(), Some(older.id.as_str()));
        assert!(r1.verify());

        // Threads newest first, replies oldest first under their comment.
        let order: Vec<_> = list_comments(&host, "v1", None).unwrap().into_iter().map(|c| c.body).collect();
        assert_eq!(order, ["newer", "older", "first reply", "second reply"]);
        let _ = (newer, r2);

        // No replies to replies, to missing comments, or across videos.
        assert!(matches!(reply(&host, &bob, "v1", &r1.id, "deeper"), Err(Error::Invalid(_))));
        assert!(matches!(reply(&host, &bob, "v1", "nope", "hi"), Err(Error::NotFound(_))));
        assert!(matches!(reply(&host, &bob, "v2", &older.id, "elsewhere"), Err(Error::Invalid(_))));
        // A reply can't be re-parented: the parent is signed.
        let moved = NewComment { parent: None, ..NewComment::sign_reply(&bob, AUDIENCE, "v1", Some(&older.id), "moved") };
        assert!(matches!(add_comment(&host, "v1", &moved, &audiences()), Err(Error::Invalid(_))));

        // Deleting a reply leaves the rest of its thread.
        delete_comment(&host, &r1.id).unwrap();
        let left: Vec<_> = list_comments(&host, "v1", None).unwrap().into_iter().map(|c| c.body).collect();
        assert_eq!(left, ["newer", "older", "second reply"]);
        assert!(matches!(delete_comment(&host, &r1.id), Err(Error::NotFound(_))));

        // Deleting a thread deletes its replies.
        delete_comment(&host, &older.id).unwrap();
        let left: Vec<_> = list_comments(&host, "v1", None).unwrap().into_iter().map(|c| c.body).collect();
        assert_eq!(left, ["newer"]);
    }

    #[test]
    fn blocked_accounts_are_hidden_until_unblocked() {
        use crate::host::access::{self, AccessEntry, ListKind};
        let (host, _dir) = host_with_videos(&["v1"]);
        let (alice, mallory) = (named("Alice"), named("Mallory"));
        let good = comment(&host, &alice, "v1", "nice").unwrap();
        let bad = comment(&host, &mallory, "v1", "spam").unwrap();
        reply(&host, &alice, "v1", &bad.id, "reply to spam").unwrap();
        reply(&host, &mallory, "v1", &good.id, "spam reply").unwrap();
        vote(&host, &mallory, "v1", Some(Vote::Dislike)).unwrap();
        vote(&host, &alice, "v1", Some(Vote::Like)).unwrap();
        vote_comment(&host, &mallory, &good.id, Some(Vote::Dislike)).unwrap();

        let block = AccessEntry { fingerprint: mallory.fingerprint(), note: String::new() };
        access::add(&host, "cats", ListKind::Block, block).unwrap();
        let bodies = |rater: Option<&str>| -> Vec<String> { list_comments(&host, "v1", rater).unwrap().into_iter().map(|c| c.body).collect() };
        assert_eq!(bodies(None), ["nice"], "the blocked thread and reply are gone");
        let s = rating_summary(&host, "v1", Some(&mallory.fingerprint())).unwrap();
        assert_eq!((s.likes, s.dislikes, s.mine), (1, 0, Some(Vote::Dislike)), "their vote isn't counted, but they see it");
        assert_eq!(list_comments(&host, "v1", None).unwrap()[0].rating.dislikes, 0);

        access::remove(&host, "cats", ListKind::Block, &mallory.fingerprint()).unwrap();
        assert_eq!(bodies(None).len(), 4);
        assert_eq!(rating_summary(&host, "v1", None).unwrap().dislikes, 1);
    }
}
