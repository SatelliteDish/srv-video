//! The feeds this host publishes. Each has a slug (its URL name) and an owner account.
//!
//! Feed XML isn't stored: [`render`] builds it from the database on request, so it's always
//! consistent with the videos table and picks up `public_url` changes immediately.
use rsa::RsaPublicKey;
use rusqlite::{OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};
use std::fs;

use super::{Host, video};
use crate::{
    Error, Result, account,
    feed::Feed,
    unix_now,
};

pub(super) const SCHEMA_V1: &str = "
    CREATE TABLE feeds (
        slug        TEXT PRIMARY KEY,
        owner       TEXT NOT NULL,  -- account fingerprint
        owner_key   TEXT NOT NULL,  -- SPKI PEM, published in the feed
        title       TEXT NOT NULL,
        link        TEXT NOT NULL,
        description TEXT NOT NULL,
        image       TEXT,
        created_at  INTEGER NOT NULL
    );
    CREATE INDEX feeds_by_owner ON feeds (owner);
";

const MAX_SLUG_LEN: usize = 64;

/// The editable parts of a feed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FeedFields {
    pub title: String,
    pub link: String,
    pub description: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedInfo {
    pub slug: String,
    /// Fingerprint of the owning account.
    pub owner: String,
    #[serde(flatten)]
    pub fields: FeedFields,
    pub created_at: u64,
}

/// Slugs appear in URLs: 1–64 of `a-z`, `0-9` and `-`, not starting or ending with `-`.
pub fn validate_slug(slug: &str) -> Result<()> {
    let ok = !slug.is_empty()
        && slug.len() <= MAX_SLUG_LEN
        && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !slug.starts_with('-')
        && !slug.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "\"{slug}\" isn't a valid feed slug: use 1-{MAX_SLUG_LEN} lowercase letters, digits and dashes"
        )))
    }
}

fn validate_fields(fields: &FeedFields) -> Result<()> {
    if fields.title.trim().is_empty() {
        return Err(Error::Invalid("a feed needs a title".into()));
    }
    Ok(())
}

pub fn create(host: &Host, slug: &str, owner: &RsaPublicKey, fields: FeedFields) -> Result<FeedInfo> {
    validate_slug(slug)?;
    validate_fields(&fields)?;
    let info = FeedInfo {
        slug: slug.to_string(),
        owner: account::fingerprint(owner),
        fields,
        created_at: unix_now(),
    };
    let FeedFields { title, link, description, image } = &info.fields;
    let inserted = host.db.execute(
        "INSERT INTO feeds (slug, owner, owner_key, title, link, description, image, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT (slug) DO NOTHING",
        params![
            info.slug,
            info.owner,
            account::public_key_to_pem(owner),
            title,
            link,
            description,
            image,
            info.created_at
        ],
    )?;
    if inserted == 0 {
        return Err(Error::Conflict(format!("a feed called \"{slug}\" already exists")));
    }
    Ok(info)
}

const SELECT: &str = "SELECT slug, owner, title, link, description, image, created_at FROM feeds";

fn from_row(row: &Row) -> rusqlite::Result<FeedInfo> {
    Ok(FeedInfo {
        slug: row.get(0)?,
        owner: row.get(1)?,
        fields: FeedFields {
            title: row.get(2)?,
            link: row.get(3)?,
            description: row.get(4)?,
            image: row.get(5)?,
        },
        created_at: row.get(6)?,
    })
}

pub fn get(host: &Host, slug: &str) -> Result<Option<FeedInfo>> {
    Ok(host.db.query_row(&format!("{SELECT} WHERE slug = ?1"), [slug], from_row).optional()?)
}

/// Like [`get`], but a missing feed is an error.
pub fn require(host: &Host, slug: &str) -> Result<FeedInfo> {
    get(host, slug)?.ok_or_else(|| Error::NotFound(format!("feed \"{slug}\"")))
}

pub fn list(host: &Host) -> Result<Vec<FeedInfo>> {
    query(host, &format!("{SELECT} ORDER BY slug"), [])
}

pub fn list_owned(host: &Host, owner_fingerprint: &str) -> Result<Vec<FeedInfo>> {
    query(host, &format!("{SELECT} WHERE owner = ?1 ORDER BY slug"), [owner_fingerprint])
}

fn query(host: &Host, sql: &str, params: impl rusqlite::Params) -> Result<Vec<FeedInfo>> {
    host.db
        .prepare(sql)?
        .query_map(params, from_row)?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
}

pub fn update(host: &Host, slug: &str, fields: FeedFields) -> Result<FeedInfo> {
    validate_fields(&fields)?;
    let FeedFields { title, link, description, image } = &fields;
    let updated = host.db.execute(
        "UPDATE feeds SET title = ?2, link = ?3, description = ?4, image = ?5 WHERE slug = ?1",
        params![slug, title, link, description, image],
    )?;
    if updated == 0 {
        return Err(Error::NotFound(format!("feed \"{slug}\"")));
    }
    require(host, slug)
}

/// Deletes the feed, its videos, and their files.
pub fn remove(host: &Host, slug: &str) -> Result<()> {
    let files = video::files_in_feed(host, slug)?;
    if host.db.execute("DELETE FROM feeds WHERE slug = ?1", [slug])? == 0 {
        return Err(Error::NotFound(format!("feed \"{slug}\"")));
    }
    // Rows are gone (ON DELETE CASCADE), so a file that fails to delete is only wasted space.
    for file in files {
        let _ = fs::remove_file(file);
    }
    Ok(())
}

/// The feed as served to viewers.
pub fn render(host: &Host, slug: &str) -> Result<Feed> {
    let (info, owner_key) = host
        .db
        .query_row(
            "SELECT slug, owner, title, link, description, image, created_at, owner_key
             FROM feeds WHERE slug = ?1",
            [slug],
            |row| Ok((from_row(row)?, row.get::<_, String>(7)?)),
        )
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("feed \"{slug}\"")))?;

    let FeedFields { title, link, description, image } = info.fields;
    Ok(Feed {
        title,
        link,
        description,
        image,
        owner: account::public_key_from_pem(&owner_key)?,
        videos: video::posts(host, slug)?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::account::tests::sample as sample_account;

    pub fn fields(title: &str) -> FeedFields {
        FeedFields { title: title.into(), link: "https://example.com".into(), ..Default::default() }
    }

    #[test]
    fn slugs() {
        for ok in ["cats", "my-feed-2", "a"] {
            assert!(validate_slug(ok).is_ok(), "{ok}");
        }
        for bad in ["", "Cats", "my feed", "-a", "a-", "a/b", "é", &"a".repeat(65)] {
            assert!(validate_slug(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn create_get_list_update_remove() {
        let (host, _dir) = Host::for_test();
        let (alice, bob) = (sample_account(), sample_account());
        create(&host, "a", &alice.public_key(), fields("A")).unwrap();
        create(&host, "b", &bob.public_key(), fields("B")).unwrap();

        assert!(matches!(
            create(&host, "a", &bob.public_key(), fields("Again")),
            Err(Error::Conflict(_))
        ));
        assert_eq!(get(&host, "a").unwrap().unwrap().owner, alice.fingerprint());
        assert_eq!(list(&host).unwrap().len(), 2);
        let owned: Vec<_> = list_owned(&host, &bob.fingerprint()).unwrap().into_iter().map(|f| f.slug).collect();
        assert_eq!(owned, ["b"]);

        let updated = update(&host, "a", fields("A2")).unwrap();
        assert_eq!(updated.fields.title, "A2");
        assert!(matches!(update(&host, "nope", fields("x")), Err(Error::NotFound(_))));
        assert!(update(&host, "a", fields(" ")).is_err());

        remove(&host, "a").unwrap();
        assert_eq!(get(&host, "a").unwrap(), None);
        assert!(matches!(remove(&host, "a"), Err(Error::NotFound(_))));
    }

    #[test]
    fn renders_a_valid_feed() {
        let (host, _dir) = Host::for_test();
        let owner = sample_account();
        create(&host, "a", &owner.public_key(), fields("A")).unwrap();

        let feed = render(&host, "a").unwrap();
        assert_eq!(feed.title, "A");
        assert_eq!(account::fingerprint(&feed.owner), owner.fingerprint());
        // Survives the trip viewers make.
        assert_eq!(Feed::from_xml(&feed.clone().to_xml().unwrap()).unwrap(), feed);
    }
}
