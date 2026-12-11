//! The feeds this host publishes. Each has a slug (its URL name) and an owner account.
//!
//! Feed XML isn't stored: [`render`] builds it from the database on request, so it's always
//! consistent with the videos table and picks up `public_url` changes immediately.
use rsa::RsaPublicKey;
use super::sql::{self, Optional as _, Row, params};
use serde::{Deserialize, Serialize};

use super::{Host, StoredFile, image, video};
use crate::{
    Error, Result, account,
    feed::{Access, Feed},
    protocol, unix_now,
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

/// An uploaded feed picture, served by the host. Used instead of `image` (a URL) when set.
pub(super) const SCHEMA_V2: &str = "
    ALTER TABLE feeds ADD COLUMN image_file TEXT;  -- relative to the data dir
    ALTER TABLE feeds ADD COLUMN image_mime TEXT;
";

/// Feeds the creator recommends, as a JSON array of feed URLs.
pub(super) const SCHEMA_V3: &str = "
    ALTER TABLE feeds ADD COLUMN related TEXT NOT NULL DEFAULT '[]';
";

const IMAGE_DIR: &str = "feed-images";

/// Most related feeds (and related videos per video) a creator can list.
pub const MAX_RELATED: usize = 50;

const MAX_SLUG_LEN: usize = 64;

/// The editable parts of a feed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FeedFields {
    pub title: String,
    pub link: String,
    pub description: String,
    /// URL of an image hosted elsewhere. An uploaded image ([`set_image`]) takes priority.
    pub image: Option<String>,
    /// Other srv feeds this one recommends, by feed URL.
    #[serde(default)]
    pub related: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedInfo {
    pub slug: String,
    /// Fingerprint of the owning account.
    pub owner: String,
    #[serde(flatten)]
    pub fields: FeedFields,
    /// Whether the host stores an uploaded picture for this feed.
    #[serde(default)]
    pub has_image_file: bool,
    pub created_at: u64,
    /// Who can see the feed. Changed with `host::access::set_access`, not with the other
    /// fields, so editing a feed can't accidentally make it public.
    #[serde(default)]
    pub access: Access,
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
    if fields.related.len() > MAX_RELATED {
        return Err(Error::Invalid(format!("a feed can list at most {MAX_RELATED} related feeds")));
    }
    if let Some(bad) = fields.related.iter().find(|url| !crate::feed::reference::is_web_url(url)) {
        return Err(Error::Invalid(format!("\"{bad}\" isn't a feed URL (related feeds must be srv feeds on the web)")));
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
        has_image_file: false,
        created_at: unix_now(),
        access: Access::Public,
    };
    let FeedFields { title, link, description, image, related } = &info.fields;
    let inserted = host.db.execute(
        "INSERT INTO feeds (slug, owner, owner_key, title, link, description, image, created_at, related)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT (slug) DO NOTHING",
        params![
            info.slug,
            info.owner,
            account::public_key_to_pem(owner),
            title,
            link,
            description,
            image,
            info.created_at,
            serde_json::to_string(related)?
        ],
    )?;
    if inserted == 0 {
        return Err(Error::Conflict(format!("a feed called \"{slug}\" already exists")));
    }
    Ok(info)
}

const COLUMNS: &str =
    "slug, owner, title, link, description, image, created_at, image_file IS NOT NULL, access, related";

fn from_row(row: &Row) -> sql::Result<FeedInfo> {
    Ok(FeedInfo {
        slug: row.get(0)?,
        owner: row.get(1)?,
        fields: FeedFields {
            title: row.get(2)?,
            link: row.get(3)?,
            description: row.get(4)?,
            image: row.get(5)?,
            related: serde_json::from_str(&row.get::<_, String>(9)?)
                .map_err(|e| sql::Error::Decode(e.to_string()))?,
        },
        created_at: row.get(6)?,
        has_image_file: row.get(7)?,
        access: row.get::<_, String>(8)?.parse().map_err(|e: String| {
            sql::Error::Decode(e.to_string())
        })?,
    })
}

pub fn get(host: &Host, slug: &str) -> Result<Option<FeedInfo>> {
    Ok(host.db.query_row(&format!("SELECT {COLUMNS} FROM feeds WHERE slug = ?1"), [slug], from_row).optional()?)
}

/// Like [`get`], but a missing feed is an error.
pub fn require(host: &Host, slug: &str) -> Result<FeedInfo> {
    get(host, slug)?.ok_or_else(|| Error::NotFound(format!("feed \"{slug}\"")))
}

pub fn list(host: &Host) -> Result<Vec<FeedInfo>> {
    query(host, &format!("SELECT {COLUMNS} FROM feeds ORDER BY slug"), params![])
}

pub fn list_owned(host: &Host, owner_fingerprint: &str) -> Result<Vec<FeedInfo>> {
    query(host, &format!("SELECT {COLUMNS} FROM feeds WHERE owner = ?1 ORDER BY slug"), [owner_fingerprint])
}

fn query(host: &Host, sql: &str, params: impl sql::Params) -> Result<Vec<FeedInfo>> {
    host.db
        .prepare(sql)?
        .query_map(params, from_row)?
        .collect::<sql::Result<_>>()
        .map_err(Into::into)
}

pub fn update(host: &Host, slug: &str, fields: FeedFields) -> Result<FeedInfo> {
    validate_fields(&fields)?;
    let FeedFields { title, link, description, image, related } = &fields;
    let updated = host.db.execute(
        "UPDATE feeds SET title = ?2, link = ?3, description = ?4, image = ?5, related = ?6 WHERE slug = ?1",
        params![slug, title, link, description, image, serde_json::to_string(related)?],
    )?;
    if updated == 0 {
        return Err(Error::NotFound(format!("feed \"{slug}\"")));
    }
    require(host, slug)
}

/// Stores an uploaded picture for the feed, replacing any previous one.
pub fn set_image(host: &Host, slug: &str, bytes: &[u8]) -> Result<FeedInfo> {
    let old = image_file(host, slug)?;
    require(host, slug)?;
    let kind = image::validate(bytes, "feed image")?;
    let rel = image::store(&host.blobs, IMAGE_DIR, slug, bytes, kind)?;
    host.db.execute(
        "UPDATE feeds SET image_file = ?2, image_mime = ?3 WHERE slug = ?1",
        params![slug, rel, kind.mime],
    )?;
    // A new format means a new file name; the old one is now unused.
    if let Some(old) = old
        && old.key != rel
    {
        host.blobs.delete(&old.key);
    }
    require(host, slug)
}

/// Removes the uploaded picture, so the feed's image URL (if any) is used again.
pub fn remove_image(host: &Host, slug: &str) -> Result<FeedInfo> {
    let old = image_file(host, slug)?;
    require(host, slug)?;
    host.db.execute("UPDATE feeds SET image_file = NULL, image_mime = NULL WHERE slug = ?1", [slug])?;
    if let Some(old) = old {
        host.blobs.delete(&old.key);
    }
    require(host, slug)
}

/// The uploaded picture to serve, if the feed has one.
pub fn image_file(host: &Host, slug: &str) -> Result<Option<StoredFile>> {
    let row: Option<(Option<String>, Option<String>)> = host
        .db
        .query_row("SELECT image_file, image_mime FROM feeds WHERE slug = ?1", [slug], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    Ok(match row {
        Some((Some(key), Some(mime))) => Some(StoredFile { key, mime }),
        _ => None,
    })
}

/// Deletes the feed, its videos, and their files.
pub fn remove(host: &Host, slug: &str) -> Result<()> {
    let mut files = video::files_in_feed(host, slug)?;
    let caches = video::caches_in_feed(host, slug)?;
    files.extend(image_file(host, slug)?.map(|f| f.key));
    // The feed goes last, so if this stops partway the rest can still be removed by trying again.
    for video in super::video::list(host, slug)? {
        super::social::remove_for_video(host, &video.id)?;
        host.db.execute("DELETE FROM videos WHERE id = ?1", [&video.id])?;
    }
    super::access::remove_for_feed(host, slug)?;
    super::upload::forget_for_feed(host, slug)?;
    if host.db.execute("DELETE FROM feeds WHERE slug = ?1", [slug])? == 0 {
        return Err(Error::NotFound(format!("feed \"{slug}\"")));
    }
    // The rows are gone, so a file that fails to delete is only wasted space.
    for file in files {
        host.blobs.delete(&file);
    }
    for cache in caches {
        host.blobs.delete_folder(&cache);
    }
    Ok(())
}

/// `url?access=token`, if there's a token.
pub(super) fn with_token(url: String, token: Option<&str>) -> String {
    match token {
        Some(token) => format!("{url}?access={token}"),
        None => url,
    }
}

/// The feed as served to anyone. For members-only feeds, see [`render_for`].
pub fn render(host: &Host, slug: &str) -> Result<Feed> {
    render_for(host, slug, None)
}

/// The feed as served to a viewer. `access_token`, given to an allowed viewer of a
/// members-only feed, is added to the URLs they need it for (`?access=`): video streams and
/// the video's comment/rating/view routes, plus thumbnails and the picture when the feed is
/// fully private. Players can't send login headers, hence tokens in URLs.
pub fn render_for(host: &Host, slug: &str, access_token: Option<&str>) -> Result<Feed> {
    let (info, owner_key) = host
        .db
        .query_row(
            &format!("SELECT {COLUMNS}, owner_key FROM feeds WHERE slug = ?1"),
            [slug],
            |row| Ok((from_row(row)?, row.get::<_, String>(10)?)),
        )
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("feed \"{slug}\"")))?;

    let FeedFields { title, link, description, image, related } = info.fields;
    let token = access_token.filter(|_| info.access.members_only());
    let image = if info.has_image_file {
        Some(with_token(protocol::feed_image_url(&host.config.public_url, slug), token.filter(|_| info.access == Access::Private)))
    } else {
        image
    };
    Ok(Feed {
        title,
        link,
        description,
        image,
        access: info.access,
        related,
        owner: Some(account::public_key_from_pem(&owner_key)?),
        videos: video::posts(host, slug, info.access, token)?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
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

        let related = FeedFields { related: vec!["https://other.example/feeds/b.xml".into()], ..fields("A2") };
        assert_eq!(update(&host, "a", related).unwrap().fields.related, ["https://other.example/feeds/b.xml"]);
        let youtube = FeedFields { related: vec!["youtube.com/@someone".into()], ..fields("A2") };
        assert!(matches!(update(&host, "a", youtube), Err(Error::Invalid(_))));
        let updated = update(&host, "a", fields("A2")).unwrap();
        assert_eq!(updated.fields.title, "A2");
        assert!(matches!(update(&host, "nope", fields("x")), Err(Error::NotFound(_))));
        assert!(update(&host, "a", fields(" ")).is_err());

        remove(&host, "a").unwrap();
        assert_eq!(get(&host, "a").unwrap(), None);
        assert!(matches!(remove(&host, "a"), Err(Error::NotFound(_))));
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest-of-png";
    const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0rest-of-jpeg";

    #[test]
    fn uploaded_images() {
        let (host, _dir) = Host::for_test();
        let owner = sample_account();
        let with_url = FeedFields { image: Some("https://elsewhere.example/pic.png".into()), ..fields("A") };
        create(&host, "a", &owner.public_key(), with_url).unwrap();
        assert_eq!(render(&host, "a").unwrap().image.as_deref(), Some("https://elsewhere.example/pic.png"));

        // An upload takes priority over the URL...
        assert!(set_image(&host, "a", PNG).unwrap().has_image_file);
        assert_eq!(render(&host, "a").unwrap().image.as_deref(), Some("https://host.example/feeds/a/image"));
        let stored = image_file(&host, "a").unwrap().unwrap();
        assert_eq!((stored.mime.as_str(), fs::read(host.blobs.local_path(&stored.key).unwrap()).unwrap().as_slice()), ("image/png", PNG));

        // ...replacing it in another format removes the old file...
        set_image(&host, "a", JPEG).unwrap();
        assert!(!host.blobs.local_path(&stored.key).unwrap().exists());
        assert_eq!(image_file(&host, "a").unwrap().unwrap().mime, "image/jpeg");

        // ...and removing it brings the URL back.
        assert!(!remove_image(&host, "a").unwrap().has_image_file);
        assert_eq!(render(&host, "a").unwrap().image.as_deref(), Some("https://elsewhere.example/pic.png"));

        assert!(set_image(&host, "a", b"not an image").is_err());
        assert!(matches!(set_image(&host, "nope", PNG), Err(Error::NotFound(_))));
    }

    #[test]
    fn removing_a_feed_removes_its_image() {
        let (host, _dir) = Host::for_test();
        create(&host, "a", &sample_account().public_key(), fields("A")).unwrap();
        set_image(&host, "a", PNG).unwrap();
        let path = host.blobs.local_path(&image_file(&host, "a").unwrap().unwrap().key).unwrap();
        remove(&host, "a").unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn renders_a_valid_feed() {
        let (host, _dir) = Host::for_test();
        let owner = sample_account();
        create(&host, "a", &owner.public_key(), fields("A")).unwrap();

        let feed = render(&host, "a").unwrap();
        assert_eq!(feed.title, "A");
        assert_eq!(account::fingerprint(feed.owner.as_ref().unwrap()), owner.fingerprint());
        // Survives the trip viewers make.
        assert_eq!(Feed::from_xml(&feed.clone().to_xml().unwrap()).unwrap(), feed);
    }
}
