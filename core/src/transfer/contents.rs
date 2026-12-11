//! What one device gives another, as JSON. The phone app has its own copy of this, in
//! `apps/mobile/src/transfer/contents.ts`.
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    account::{Account, Profiles, profiles::Added},
    feed::reference::is_web_url,
    host::{HostConfig, connection::Connection},
    watch::{self, FeedState, FeedSummary, follow},
};

const VERSION: u32 = 1;
/// More than anyone follows. It also keeps what's shown before it's saved to something that can be shown.
const MAX_FOLLOWS: usize = 5000;
const MAX_ACCOUNTS: usize = 100;
const MAX_TEXT_CHARS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Follow {
    pub url: String,
    #[serde(flatten)]
    pub summary: FeedSummary,
}

#[derive(Clone, Serialize, Deserialize)]
struct WireAccount {
    name: Option<String>,
    /// PKCS#8 PEM.
    private_key: String,
}

#[derive(Serialize, Deserialize)]
struct Wire {
    version: u32,
    #[serde(default)]
    follows: Vec<Follow>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    accounts: Vec<WireAccount>,
}

/// Which parts to send, or to keep of what arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    pub follows: bool,
    /// The address of the host this person manages.
    pub host: bool,
    /// With their private keys, as an account is nothing without one.
    pub accounts: bool,
}

#[derive(Clone, Default)]
pub struct Contents {
    pub follows: Vec<Follow>,
    pub host: Option<String>,
    pub accounts: Vec<Account>,
}

/// Leaves the accounts' keys out.
impl std::fmt::Debug for Contents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Contents").field("follows", &self.follows.len()).field("host", &self.host).field("accounts", &self.accounts.len()).finish()
    }
}

/// What saving changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Saved {
    pub follows: usize,
    pub accounts: usize,
    pub host: bool,
}

impl Contents {
    /// What's on this computer.
    pub fn gather(parts: Parts) -> Result<Self> {
        let follows = match parts.follows {
            true => follow::list(&watch::open_db()?)?
                .into_iter()
                .map(|feed| {
                    let summary = match feed.state {
                        FeedState::Stale(summary) => summary,
                        FeedState::Fresh { feed, .. } => FeedSummary::from(&feed),
                    };
                    Follow { url: feed.url, summary }
                })
                .collect(),
            false => Vec::new(),
        };
        let host = match parts.host {
            true => match Connection::load() {
                Connection::Remote(url) => Some(url),
                // Managed from here, but another device would reach it at its public address.
                Connection::Local => HostConfig::load(None).ok().map(|config| config.public_url).filter(|url| !is_this_computer(url)),
            },
            false => None,
        };
        let accounts = match parts.accounts {
            true => Profiles::open()?.list()?,
            false => Vec::new(),
        };
        Ok(Self { follows, host, accounts })
    }

    /// Only some of it.
    pub fn only(&self, parts: Parts) -> Self {
        Self {
            follows: if parts.follows { self.follows.clone() } else { Vec::new() },
            host: self.host.clone().filter(|_| parts.host),
            accounts: if parts.accounts { self.accounts.clone() } else { Vec::new() },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.follows.is_empty() && self.host.is_none() && self.accounts.is_empty()
    }

    /// In a few words, such as `3 feeds and 1 account`.
    pub fn describe(&self) -> String {
        let count = |n: usize, what: &str| (n > 0).then(|| format!("{n} {what}{}", if n == 1 { "" } else { "s" }));
        let parts: Vec<_> = [count(self.follows.len(), "feed"), count(self.accounts.len(), "account"), self.host.as_ref().map(|_| "1 host".into())].into_iter().flatten().collect();
        match parts.as_slice() {
            [] => "nothing".into(),
            [only] => only.clone(),
            [most @ .., last] => format!("{} and {last}", most.join(", ")),
        }
    }

    pub(super) fn to_bytes(&self) -> Result<Vec<u8>> {
        let accounts = self
            .accounts
            .iter()
            .map(|account| Ok(WireAccount { name: account.username.clone(), private_key: account.export_private_key()? }))
            .collect::<Result<_>>()?;
        Ok(serde_json::to_vec(&Wire { version: VERSION, follows: self.follows.clone(), host: self.host.clone(), accounts })?)
    }

    /// The other device is probably this person's, but only has to have had the code, so nothing it says is
    /// trusted to make sense.
    pub(super) fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let invalid = |why: &str| Error::Invalid(format!("what the other device sent can't be used: {why}"));
        let wire: Wire = serde_json::from_slice(bytes).map_err(|_| invalid("it isn't srv settings"))?;
        if wire.version != VERSION {
            return Err(invalid("it's from a newer version of srv"));
        }
        if wire.follows.len() > MAX_FOLLOWS || wire.accounts.len() > MAX_ACCOUNTS {
            return Err(invalid("there's too much of it"));
        }
        let short = |text: String| text.chars().take(MAX_TEXT_CHARS).collect::<String>();
        let follows = wire
            .follows
            .into_iter()
            .filter(|follow| is_web_url(&follow.url))
            .map(|Follow { url, summary: FeedSummary { title, description, link, image } }| Follow {
                url,
                summary: FeedSummary { title: short(title), description: short(description), link: short(link), image: image.filter(|url| is_web_url(url)) },
            })
            .collect();
        let accounts = wire
            .accounts
            .into_iter()
            .map(|WireAccount { name, private_key }| {
                let mut account = Account::import_private_key(&private_key).map_err(|_| invalid("one of the accounts has a key that doesn't work"))?;
                account.username = name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty() && name.chars().count() <= crate::api::social::MAX_NAME_CHARS && !name.chars().any(char::is_control));
                Ok(account)
            })
            .collect::<Result<_>>()?;
        let host = wire.host.filter(|url| is_web_url(url)).map(|url| url.trim_end_matches('/').to_string());
        Ok(Self { follows, host, accounts })
    }

    /// Adds these to what's on this computer. Nothing that's already here is changed, except for which
    /// host is managed, if there's one in here.
    pub fn save(&self) -> Result<Saved> {
        let mut saved = Saved::default();
        if !self.follows.is_empty() {
            let mut db = watch::open_db()?;
            let tx = db.transaction()?;
            for Follow { url, summary } in &self.follows {
                saved.follows += usize::from(follow::follow_summary(&tx, url, summary)?);
            }
            tx.commit()?;
        }
        if !self.accounts.is_empty() {
            let profiles = Profiles::open()?;
            for account in &self.accounts {
                saved.accounts += usize::from(profiles.keep(account)? == Added::New);
            }
        }
        if let Some(url) = self.host.clone() {
            Connection::Remote(url).save()?;
            saved.host = true;
        }
        Ok(saved)
    }
}

/// Whether an address only means something on the computer that it's used on.
fn is_this_computer(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else { return true };
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::tests::sample_named;
    use serde_json::json;

    fn follow(url: &str) -> Follow {
        Follow { url: url.into(), summary: FeedSummary { title: "Cats".into(), description: "d".into(), link: "l".into(), image: None } }
    }

    #[test]
    fn contents_are_read_back() {
        let account = sample_named("Alice");
        let contents = Contents { follows: vec![follow("https://a/feeds/x.xml")], host: Some("https://h".into()), accounts: vec![account.clone()] };
        let read = Contents::from_bytes(&contents.to_bytes().unwrap()).unwrap();
        assert_eq!((&read.follows, &read.host), (&contents.follows, &contents.host));
        assert_eq!((read.accounts[0].fingerprint(), read.accounts[0].username.as_deref()), (account.fingerprint(), Some("Alice")));
        assert_eq!(contents.describe(), "1 feed, 1 account and 1 host");
        assert_eq!(Contents::default().describe(), "nothing");
        assert!(!format!("{contents:?}").contains("PRIVATE"));
        let some = contents.only(Parts { follows: true, host: false, accounts: false });
        assert_eq!((some.follows.len(), some.host, some.accounts.len()), (1, None, 0));
        assert!(contents.only(Parts { follows: false, host: false, accounts: false }).is_empty());
    }

    #[test]
    fn what_arrives_isnt_trusted() {
        let read = |value: serde_json::Value| Contents::from_bytes(value.to_string().as_bytes());
        let feed = |url: &str| json!({ "url": url, "title": "t".repeat(9000), "description": "", "link": "", "image": "file:///x" });
        let contents = read(json!({ "version": 1, "host": "javascript:x", "follows": [feed("file:///etc/passwd"), feed("https://ok")], "something": "new" })).unwrap();
        assert_eq!((contents.follows.len(), contents.host), (1, None));
        assert_eq!((contents.follows[0].summary.title.len(), contents.follows[0].summary.image.as_deref()), (MAX_TEXT_CHARS, None));
        for bad in [json!([]), json!({}), json!({ "version": 2 }), json!({ "version": 1, "accounts": [{ "name": null, "private_key": "x" }] }), json!({ "version": 1, "follows": vec![feed("https://a"); MAX_FOLLOWS + 1] })] {
            assert!(read(bad).is_err());
        }
        assert!(Contents::from_bytes(b"\xff").is_err());
    }

    #[test]
    fn only_addresses_that_mean_something_elsewhere_are_sent() {
        for here in ["http://127.0.0.1:8080", "http://localhost:8080", "http://[::1]:1", "http://0.0.0.0", "nonsense"] {
            assert!(is_this_computer(here), "{here}");
        }
        for elsewhere in ["https://videos.example/video", "http://192.168.1.5:8080"] {
            assert!(!is_this_computer(elsewhere), "{elsewhere}");
        }
    }
}
