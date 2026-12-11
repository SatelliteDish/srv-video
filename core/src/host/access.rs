//! Who may see and interact with each feed.
//!
//! Each feed has an [`Access`] mode and two lists of accounts (by fingerprint, with a note
//! for the host's own reference):
//! - **block**: used while the feed is public. Blocked accounts can't comment or rate, and
//!   what they already posted is hidden. Watching can't be blocked: anyone can watch
//!   without an account.
//! - **allow**: used while the feed is private or a teaser. Only listed accounts (plus the
//!   feed's owner and the host's admins) can watch and interact; for a private feed, see it at
//!   all.
//!
//! Both lists are kept whatever the mode, and only the one matching the mode is used, so
//! switching modes never turns a ban list into an allow list.
//!
//! Lists can be imported and exported as CSV (`fingerprint,note`) or JSON, to connect them
//! with other tools (a membership platform's export, say): see [`parse_entries`].
use super::sql::{self, Optional as _, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use super::{Host, feed_store::{self, FeedInfo}, video};
use crate::{Error, Result};
pub use crate::feed::Access;

pub(super) const SCHEMA_V1: &str = "
    DROP TABLE IF EXISTS followers;  -- follower counts were removed
    ALTER TABLE feeds ADD COLUMN access TEXT NOT NULL DEFAULT 'public';
    CREATE TABLE feed_access (
        feed        TEXT NOT NULL REFERENCES feeds (slug) ON DELETE CASCADE,
        kind        TEXT NOT NULL,  -- 'block' or 'allow'
        fingerprint TEXT NOT NULL,
        note        TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (feed, kind, fingerprint)
    );
";

/// Which of a feed's two lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    /// Used while the feed is public.
    Block,
    /// Used while the feed is private or a teaser.
    Allow,
}

impl ListKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            ListKind::Block => "block",
            ListKind::Allow => "allow",
        }
    }

    /// The list a feed in `access` mode uses.
    pub const fn for_access(access: Access) -> Self {
        if access.members_only() { ListKind::Allow } else { ListKind::Block }
    }
}

impl std::str::FromStr for ListKind {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "block" => Ok(ListKind::Block),
            "allow" => Ok(ListKind::Allow),
            other => Err(Error::Invalid(format!("\"{other}\" isn't a list: use block or allow"))),
        }
    }
}

impl std::fmt::Display for ListKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessEntry {
    /// Account fingerprint: 64 lowercase hex characters.
    pub fingerprint: String,
    /// For the host's own reference, e.g. "Patreon: jane".
    #[serde(default)]
    pub note: String,
}

/// A feed's mode and both of its lists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessLists {
    pub access: Access,
    pub block: Vec<AccessEntry>,
    pub allow: Vec<AccessEntry>,
}

impl AccessLists {
    pub fn get(&self, kind: ListKind) -> &[AccessEntry] {
        match kind {
            ListKind::Block => &self.block,
            ListKind::Allow => &self.allow,
        }
    }
}

/// A fingerprint in its stored form (trimmed, lowercase), or an error saying what's wrong.
pub fn normalize_fingerprint(raw: &str) -> Result<String> {
    let fingerprint = raw.trim().to_ascii_lowercase();
    if fingerprint.len() == 64 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(fingerprint)
    } else {
        Err(Error::Invalid(format!(
            "\"{}\" isn't an account fingerprint (64 hex characters, shown on the account page)",
            raw.trim()
        )))
    }
}

fn clean(entry: AccessEntry) -> Result<AccessEntry> {
    let note = entry.note.trim();
    if note.chars().any(char::is_control) || note.chars().count() > 200 {
        return Err(Error::Invalid("notes must be one line of at most 200 characters".into()));
    }
    Ok(AccessEntry { fingerprint: normalize_fingerprint(&entry.fingerprint)?, note: note.to_string() })
}

/// `existing` plus `incoming`, without duplicates. An incoming entry's note replaces the
/// existing one unless it's empty. Returns the merged list and how many accounts were new.
pub fn merge(existing: &[AccessEntry], incoming: Vec<AccessEntry>) -> (Vec<AccessEntry>, usize) {
    let mut merged = existing.to_vec();
    let mut added = 0;
    for entry in incoming {
        match merged.iter_mut().find(|e| e.fingerprint == entry.fingerprint) {
            Some(e) if !entry.note.is_empty() => e.note = entry.note,
            Some(_) => {}
            None => {
                merged.push(entry);
                added += 1;
            }
        }
    }
    (merged, added)
}

// ---- Storage ----

pub fn set_access(host: &Host, slug: &str, access: Access) -> Result<()> {
    if host.db.execute("UPDATE feeds SET access = ?2 WHERE slug = ?1", [slug, access.as_str()])? == 0 {
        return Err(Error::NotFound(format!("feed \"{slug}\"")));
    }
    Ok(())
}

pub fn list(host: &Host, slug: &str, kind: ListKind) -> Result<Vec<AccessEntry>> {
    host.db
        .prepare("SELECT fingerprint, note FROM feed_access WHERE feed = ?1 AND kind = ?2 ORDER BY note, fingerprint")?
        .query_map([slug, kind.as_str()], |row| Ok(AccessEntry { fingerprint: row.get(0)?, note: row.get(1)? }))?
        .collect::<sql::Result<_>>()
        .map_err(Into::into)
}

pub fn lists(host: &Host, slug: &str) -> Result<AccessLists> {
    let feed = feed_store::require(host, slug)?;
    Ok(AccessLists { access: feed.access, block: list(host, slug, ListKind::Block)?, allow: list(host, slug, ListKind::Allow)? })
}

/// Replaces a whole list. Entries are checked and de-duplicated first; nothing changes if
/// any is invalid.
pub fn replace(host: &Host, slug: &str, kind: ListKind, entries: Vec<AccessEntry>) -> Result<()> {
    feed_store::require(host, slug)?;
    let cleaned = entries.into_iter().map(clean).collect::<Result<Vec<_>>>()?;
    let (entries, _) = merge(&[], cleaned);
    let current = list(host, slug, kind)?;
    let wanted: HashMap<&str, &str> = entries.iter().map(|e| (e.fingerprint.as_str(), e.note.as_str())).collect();
    let changed: Vec<&AccessEntry> = {
        let existing: HashMap<&str, &str> = current.iter().map(|e| (e.fingerprint.as_str(), e.note.as_str())).collect();
        entries.iter().filter(|e| existing.get(e.fingerprint.as_str()) != Some(&e.note.as_str())).collect()
    };
    let gone: Vec<&str> = current.iter().map(|e| e.fingerprint.as_str()).filter(|f| !wanted.contains_key(f)).collect();

    // Only what's different, a batch at a time, as a list can be more than one transaction can
    // change on some databases. New entries first, and it all works if it's run again after failing.
    for batch in changed.chunks(sql::BATCH_ROWS / 4) {
        let places: Vec<String> = (0..batch.len()).map(|i| format!("(?1, ?2, ?{}, ?{})", i * 2 + 3, i * 2 + 4)).collect();
        let mut values = params![slug, kind.as_str()];
        values.extend(batch.iter().flat_map(|e| params![e.fingerprint, e.note]));
        host.db.execute(
            &format!(
                "INSERT INTO feed_access (feed, kind, fingerprint, note) VALUES {}
                 ON CONFLICT (feed, kind, fingerprint) DO UPDATE SET note = excluded.note",
                places.join(", ")
            ),
            values,
        )?;
    }
    for batch in gone.chunks(sql::BATCH_ROWS / 4) {
        let places: Vec<String> = (0..batch.len()).map(|i| format!("?{}", i + 3)).collect();
        let mut values = params![slug, kind.as_str()];
        values.extend(batch.iter().flat_map(|f| params![f]));
        host.db.execute(&format!("DELETE FROM feed_access WHERE feed = ?1 AND kind = ?2 AND fingerprint IN ({})", places.join(", ")), values)?;
    }
    Ok(())
}

/// Removes a feed's lists, before the feed goes.
pub(super) fn remove_for_feed(host: &Host, feed: &str) -> Result<()> {
    sql::repeat_until_done(
        &host.db,
        &format!(
            "DELETE FROM feed_access WHERE (feed, kind, fingerprint) IN
             (SELECT feed, kind, fingerprint FROM feed_access WHERE feed = ?1 LIMIT {})",
            sql::BATCH_ROWS
        ),
        params![feed],
    )?;
    Ok(())
}

/// Adds or updates one entry.
pub fn add(host: &Host, slug: &str, kind: ListKind, entry: AccessEntry) -> Result<()> {
    feed_store::require(host, slug)?;
    let e = clean(entry)?;
    host.db.execute(
        "INSERT INTO feed_access (feed, kind, fingerprint, note) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (feed, kind, fingerprint) DO UPDATE SET note = excluded.note",
        params![slug, kind.as_str(), e.fingerprint, e.note],
    )?;
    Ok(())
}

/// Returns whether it was listed.
pub fn remove(host: &Host, slug: &str, kind: ListKind, fingerprint: &str) -> Result<bool> {
    let fingerprint = normalize_fingerprint(fingerprint)?;
    Ok(host.db.execute(
        "DELETE FROM feed_access WHERE feed = ?1 AND kind = ?2 AND fingerprint = ?3",
        [slug, kind.as_str(), &fingerprint],
    )? > 0)
}

fn listed(host: &Host, slug: &str, kind: ListKind, fingerprint: &str) -> Result<bool> {
    Ok(host
        .db
        .query_row(
            "SELECT 1 FROM feed_access WHERE feed = ?1 AND kind = ?2 AND fingerprint = ?3",
            [slug, kind.as_str(), fingerprint],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

// ---- Enforcement ----

/// What someone is trying to do with a feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// See the feed itself: its XML, thumbnails and picture. Public for teasers.
    See,
    /// Watch videos and read comments, ratings and views.
    Watch,
    /// Comment or rate. Needs an account even on public feeds.
    Interact,
}

/// Whether `account` is allowed under the feed's current mode: not blocked (public), or
/// listed, the owner or an admin (private, teaser). Anonymous viewers are allowed only on
/// public feeds.
pub fn is_allowed(host: &Host, feed: &FeedInfo, account: Option<&str>) -> Result<bool> {
    let Some(fp) = account else { return Ok(!feed.access.members_only()) };
    if fp == feed.owner || host.config.is_admin(fp) {
        return Ok(true);
    }
    Ok(match feed.access {
        Access::Public => !listed(host, &feed.slug, ListKind::Block, fp)?,
        Access::Private | Access::Teaser => listed(host, &feed.slug, ListKind::Allow, fp)?,
    })
}

/// Checks `account` may do `action` on `feed`. Fails with `Unauthorized` when signing in might
/// help, and `Forbidden` when this account can't.
pub fn require(host: &Host, feed: &FeedInfo, account: Option<&str>, action: Action) -> Result<()> {
    let checked = match (feed.access, action) {
        (_, Action::Interact) => true,
        (Access::Public, _) | (Access::Teaser, Action::See) => false,
        _ => true,
    };
    if !checked {
        return Ok(());
    }
    match account {
        None => Err(Error::Unauthorized("this feed is for members: sign in with an account on its list".into())),
        Some(_) if is_allowed(host, feed, account)? => Ok(()),
        Some(_) if feed.access.members_only() => Err(Error::Forbidden("your account isn't on this feed's list".into())),
        Some(_) => Err(Error::Forbidden("this feed's owner has blocked your account".into())),
    }
}

/// [`require`] for the feed a video belongs to.
pub fn require_for_video(host: &Host, video_id: &str, account: Option<&str>, action: Action) -> Result<FeedInfo> {
    let feed = feed_store::require(host, &video::require(host, video_id)?.feed)?;
    require(host, &feed, account, action)?;
    Ok(feed)
}

/// Whose comments and ratings show on a feed: everyone not blocked (public), or only
/// allowed accounts (private, teaser). Loaded once per request.
#[derive(Debug, Clone)]
pub struct Visibility {
    feed: FeedInfo,
    /// The block list (public) or allow list (private, teaser).
    listed: HashSet<String>,
}

impl Visibility {
    pub fn of(host: &Host, feed: FeedInfo) -> Result<Self> {
        let kind = ListKind::for_access(feed.access);
        let listed = list(host, &feed.slug, kind)?.into_iter().map(|e| e.fingerprint).collect();
        Ok(Self { feed, listed })
    }

    pub fn shows(&self, host: &Host, fingerprint: &str) -> bool {
        if fingerprint == self.feed.owner || host.config.is_admin(fingerprint) {
            return true;
        }
        // Public: shown unless blocked. Members only: shown if allowed.
        self.listed.contains(fingerprint) == self.feed.access.members_only()
    }
}

// ---- Files ----

/// Import and export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `fingerprint,note` per line, optionally with that header. Extra columns are ignored.
    Csv,
    /// An array of fingerprints, or of `{ "fingerprint": …, "note": … }`.
    Json,
}

impl Format {
    /// From a file's extension: `.csv` or `.json`.
    pub fn from_path(path: &Path) -> Result<Self> {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("csv") => Ok(Format::Csv),
            Some("json") => Ok(Format::Json),
            _ => Err(Error::Invalid(format!("{} isn't a .csv or .json file", path.display()))),
        }
    }
}

/// Reads a list from a file's contents. Every entry is checked; the first bad one fails the
/// whole import, naming its line (CSV) or position (JSON).
pub fn parse_entries(bytes: &[u8], format: Format) -> Result<Vec<AccessEntry>> {
    let entries = match format {
        Format::Csv => parse_csv(bytes)?,
        Format::Json => parse_json(bytes)?,
    };
    Ok(merge(&[], entries).0)
}

fn parse_csv(bytes: &[u8]) -> Result<Vec<AccessEntry>> {
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).trim(csv::Trim::All).from_reader(bytes);
    let mut entries = Vec::new();
    for (i, record) in reader.records().enumerate() {
        let line = i + 1;
        let record = record.map_err(|e| Error::Invalid(format!("line {line}: {e}")))?;
        let first = record.get(0).unwrap_or_default();
        if first.is_empty() || (line == 1 && first.eq_ignore_ascii_case("fingerprint")) {
            continue; // blank line, or the header
        }
        let entry = AccessEntry { fingerprint: first.to_string(), note: record.get(1).unwrap_or_default().to_string() };
        entries.push(clean(entry).map_err(|e| Error::Invalid(format!("line {line}: {e}")))?);
    }
    Ok(entries)
}

fn parse_json(bytes: &[u8]) -> Result<Vec<AccessEntry>> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Item {
        Bare(String),
        Entry(AccessEntry),
    }
    let items: Vec<Item> = serde_json::from_slice(bytes)
        .map_err(|e| Error::Invalid(format!("expected a JSON array of fingerprints or {{\"fingerprint\", \"note\"}} objects ({e})")))?;
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let entry = match item {
                Item::Bare(fingerprint) => AccessEntry { fingerprint, note: String::new() },
                Item::Entry(entry) => entry,
            };
            clean(entry).map_err(|e| Error::Invalid(format!("entry {}: {e}", i + 1)))
        })
        .collect()
}

/// Writes a list in `format`: CSV with a `fingerprint,note` header, or a JSON array of
/// objects.
pub fn export_entries(entries: &[AccessEntry], format: Format) -> Result<Vec<u8>> {
    match format {
        Format::Json => Ok(serde_json::to_vec_pretty(entries)?),
        Format::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            let csv_err = |e: csv::Error| Error::Invalid(format!("couldn't write CSV: {e}"));
            writer.write_record(["fingerprint", "note"]).map_err(csv_err)?;
            for e in entries {
                writer.write_record([&e.fingerprint, &e.note]).map_err(csv_err)?;
            }
            writer.into_inner().map_err(|e| Error::Invalid(format!("couldn't write CSV: {e}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{account::tests::sample, host::feed_store::tests::fields};

    fn fp(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn entry(c: char, note: &str) -> AccessEntry {
        AccessEntry { fingerprint: fp(c), note: note.into() }
    }

    fn feed_host() -> (Host, tempfile::TempDir, String) {
        let (mut host, dir) = Host::for_test();
        let owner = sample();
        host.config.admins = vec![fp('d')];
        feed_store::create(&host, "cats", &owner.public_key(), fields("Cats")).unwrap();
        (host, dir, owner.fingerprint())
    }

    #[test]
    fn fingerprints_are_normalized() {
        assert_eq!(normalize_fingerprint(&format!("  {}  ", "AB".repeat(32))).unwrap(), "ab".repeat(32));
        for bad in ["", "abc", &"g".repeat(64), &"a".repeat(65)] {
            assert!(normalize_fingerprint(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rules_for_each_mode() {
        let (host, _dir, owner) = feed_host();
        add(&host, "cats", ListKind::Block, entry('a', "")).unwrap();
        add(&host, "cats", ListKind::Allow, entry('b', "")).unwrap();
        let feed = || feed_store::require(&host, "cats").unwrap();
        let allowed = |who: Option<&str>| is_allowed(&host, &feed(), who).unwrap();
        let (a, b, c, admin) = (fp('a'), fp('b'), fp('c'), fp('d'));

        // Public: everyone except the blocked.
        assert!(allowed(None) && allowed(Some(&b)) && allowed(Some(&c)) && !allowed(Some(&a)));
        assert!(require(&host, &feed(), None, Action::Watch).is_ok());
        assert!(matches!(require(&host, &feed(), Some(&a), Action::Interact), Err(Error::Forbidden(_))));
        assert!(require(&host, &feed(), Some(&a), Action::Watch).is_ok(), "blocking doesn't stop watching");

        // Private: only the allowed, the owner and admins. Both lists survived the switch.
        set_access(&host, "cats", Access::Private).unwrap();
        assert!(!allowed(None) && allowed(Some(&b)) && !allowed(Some(&c)) && !allowed(Some(&a)));
        assert!(allowed(Some(&owner)) && allowed(Some(&admin)));
        assert!(matches!(require(&host, &feed(), None, Action::See), Err(Error::Unauthorized(_))));
        assert!(matches!(require(&host, &feed(), Some(&c), Action::See), Err(Error::Forbidden(_))));
        assert!(require(&host, &feed(), Some(&b), Action::Watch).is_ok());

        // Teaser: the feed is public, watching isn't.
        set_access(&host, "cats", Access::Teaser).unwrap();
        assert!(require(&host, &feed(), None, Action::See).is_ok());
        assert!(matches!(require(&host, &feed(), None, Action::Watch), Err(Error::Unauthorized(_))));

        set_access(&host, "cats", Access::Public).unwrap();
        assert!(!allowed(Some(&a)), "the block list is still there");
    }

    #[test]
    fn visibility_follows_the_mode() {
        let (host, _dir, owner) = feed_host();
        add(&host, "cats", ListKind::Block, entry('a', "")).unwrap();
        add(&host, "cats", ListKind::Allow, entry('b', "")).unwrap();
        let vis = || Visibility::of(&host, feed_store::require(&host, "cats").unwrap()).unwrap();
        let v = vis();
        assert!(!v.shows(&host, &fp('a')) && v.shows(&host, &fp('b')) && v.shows(&host, &fp('c')));
        set_access(&host, "cats", Access::Teaser).unwrap();
        let v = vis();
        assert!(!v.shows(&host, &fp('a')) && v.shows(&host, &fp('b')) && !v.shows(&host, &fp('c')));
        assert!(v.shows(&host, &owner) && v.shows(&host, &fp('d')));
    }

    #[test]
    fn replacing_and_merging() {
        let (host, _dir, _) = feed_host();
        replace(&host, "cats", ListKind::Allow, vec![entry('a', "one"), entry('b', ""), entry('a', "dup")]).unwrap();
        assert_eq!(list(&host, "cats", ListKind::Allow).unwrap(), vec![entry('b', ""), entry('a', "dup")]);
        assert!(replace(&host, "cats", ListKind::Allow, vec![entry('a', ""), entry('x', "")]).is_err());
        assert_eq!(list(&host, "cats", ListKind::Allow).unwrap().len(), 2, "a bad entry changes nothing");

        let (merged, added) = merge(&[entry('a', "keep"), entry('b', "old")], vec![entry('a', ""), entry('b', "new"), entry('c', "")]);
        assert_eq!(merged, vec![entry('a', "keep"), entry('b', "new"), entry('c', "")]);
        assert_eq!(added, 1);

        assert!(remove(&host, "cats", ListKind::Allow, &fp('a').to_uppercase()).unwrap());
        assert!(!remove(&host, "cats", ListKind::Allow, &fp('a')).unwrap());
        feed_store::remove(&host, "cats").unwrap();
        let left: i64 = host.db.query_row("SELECT COUNT(*) FROM feed_access", sql::params![], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn csv_files() {
        let csv = format!("fingerprint,note\n{},\"Patreon: jane, gold tier\"\n\n{}\n{},third,extra\n", fp('a'), fp('B'), fp('c'));
        let entries = parse_entries(csv.as_bytes(), Format::Csv).unwrap();
        assert_eq!(entries, vec![entry('a', "Patreon: jane, gold tier"), entry('b', ""), entry('c', "third")]);
        let exported = export_entries(&entries, Format::Csv).unwrap();
        assert_eq!(parse_entries(&exported, Format::Csv).unwrap(), entries);

        // No header is fine; a bad line is named.
        assert_eq!(parse_entries(fp('a').as_bytes(), Format::Csv).unwrap(), vec![entry('a', "")]);
        let bad = format!("{}\nnot-a-key,x\n", fp('a'));
        let err = parse_entries(bad.as_bytes(), Format::Csv).unwrap_err().to_string();
        assert!(err.contains("line 2"), "{err}");
    }

    #[test]
    fn json_files() {
        let json = format!(r#"["{}", {{"fingerprint": "{}", "note": "vip"}}]"#, fp('a'), fp('b'));
        let entries = parse_entries(json.as_bytes(), Format::Json).unwrap();
        assert_eq!(entries, vec![entry('a', ""), entry('b', "vip")]);
        assert_eq!(parse_entries(&export_entries(&entries, Format::Json).unwrap(), Format::Json).unwrap(), entries);
        let err = parse_entries(br#"["nope"]"#, Format::Json).unwrap_err().to_string();
        assert!(err.contains("entry 1"), "{err}");
        assert!(parse_entries(b"{}", Format::Json).is_err());
    }

    #[test]
    fn formats_from_extensions() {
        assert_eq!(Format::from_path(Path::new("list.CSV")).unwrap(), Format::Csv);
        assert_eq!(Format::from_path(Path::new("a/b.json")).unwrap(), Format::Json);
        assert!(Format::from_path(Path::new("list.txt")).is_err());
    }

    #[test]
    fn long_lists_only_change_what_changed() {
        let (host, _dir, _) = feed_host();
        let fingerprint = |i: usize| format!("{i:064x}");
        let list_of = |range: std::ops::Range<usize>, note: &str| -> Vec<AccessEntry> {
            range.map(|i| AccessEntry { fingerprint: fingerprint(i), note: note.into() }).collect()
        };
        replace(&host, "cats", ListKind::Allow, list_of(0..5000, "first")).unwrap();
        assert_eq!(list(&host, "cats", ListKind::Allow).unwrap().len(), 5000);

        let mut next = list_of(2000..7000, "first");
        next[0].note = "changed".into();
        replace(&host, "cats", ListKind::Allow, next).unwrap();
        let found = list(&host, "cats", ListKind::Allow).unwrap();
        assert_eq!(found.len(), 5000);
        assert!(!found.iter().any(|e| e.fingerprint == fingerprint(0)));
        assert!(found.iter().any(|e| e.fingerprint == fingerprint(6999)));
        assert_eq!(found.iter().find(|e| e.fingerprint == fingerprint(2000)).unwrap().note, "changed");

        replace(&host, "cats", ListKind::Allow, Vec::new()).unwrap();
        assert!(list(&host, "cats", ListKind::Allow).unwrap().is_empty());
    }
}
