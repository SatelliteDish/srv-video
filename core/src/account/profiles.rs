//! The accounts stored on this computer, and which one is active.
//!
//! Layout, under the user config dir:
//! - `accounts/<fingerprint>.json`: one [`Account`] each (private, `0600` on unix)
//! - `active`: the active account's fingerprint
//!
//! Having no accounts is fine: you can watch without one.
use std::{fs, path::PathBuf};

use super::Account;
use crate::{
    Error, Result,
    dirs::{self, Role},
};

const ACCOUNTS_DIR: &str = "accounts";
const ACTIVE_FILE: &str = "active";

/// What [`Profiles::add`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    New,
    /// The key was already stored; its username was updated instead.
    Existing,
}

#[derive(Debug, Clone)]
pub struct Profiles {
    dir: PathBuf,
}

impl Profiles {
    /// The current user's profiles.
    pub fn open() -> Result<Self> {
        Self::at(dirs::config_dir(Role::User)?)
    }

    /// Profiles kept in `dir` (tests use a temp dir).
    pub fn at(dir: PathBuf) -> Result<Self> {
        dirs::ensure_dir(dir.join(ACCOUNTS_DIR))?;
        Ok(Self { dir })
    }

    fn path_of(&self, fingerprint: &str) -> Result<PathBuf> {
        // Fingerprints are hex; anything else isn't one of ours and mustn't become a path.
        if fingerprint.is_empty() || !fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Invalid(format!("\"{fingerprint}\" isn't an account fingerprint")));
        }
        Ok(self.dir.join(ACCOUNTS_DIR).join(format!("{fingerprint}.json")))
    }

    /// Every stored account, by name then fingerprint.
    pub fn list(&self) -> Result<Vec<Account>> {
        let mut accounts = Vec::new();
        for entry in fs::read_dir(self.dir.join(ACCOUNTS_DIR))? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                accounts.push(Account::load_from(&path)?);
            }
        }
        accounts.sort_by_cached_key(|a| (a.display_name().to_lowercase(), a.fingerprint()));
        Ok(accounts)
    }

    pub fn get(&self, fingerprint: &str) -> Result<Option<Account>> {
        let path = self.path_of(fingerprint)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        Account::load_from(&path).map(Some)
    }

    /// The active account. `None` if there isn't one, or it was removed.
    pub fn active(&self) -> Result<Option<Account>> {
        let path = self.dir.join(ACTIVE_FILE);
        if !path.try_exists()? {
            return Ok(None);
        }
        let fingerprint = fs::read_to_string(path)?;
        match self.get(fingerprint.trim()) {
            Ok(account) => Ok(account),
            Err(Error::Invalid(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn set_active(&self, fingerprint: &str) -> Result<()> {
        if self.get(fingerprint)?.is_none() {
            return Err(Error::NotFound(format!("account {fingerprint}")));
        }
        dirs::write_atomic(&self.dir.join(ACTIVE_FILE), fingerprint.as_bytes(), false)
    }

    /// Stores `account` and makes it active. If its key is already stored, the stored one
    /// takes `account`'s username.
    pub fn add(&self, account: Account) -> Result<Added> {
        let fingerprint = account.fingerprint();
        let added = if self.get(&fingerprint)?.is_some() { Added::Existing } else { Added::New };
        self.save(&account)?;
        self.set_active(&fingerprint)?;
        Ok(added)
    }

    /// Stores `account` without switching to it, unless there's no account to switch from. One that's
    /// already here keeps its name.
    pub fn keep(&self, account: &Account) -> Result<Added> {
        let fingerprint = account.fingerprint();
        let added = if self.get(&fingerprint)?.is_some() {
            Added::Existing
        } else {
            self.save(account)?;
            Added::New
        };
        if self.active()?.is_none() {
            self.set_active(&fingerprint)?;
        }
        Ok(added)
    }

    /// Writes `account` (e.g. after a rename).
    pub fn save(&self, account: &Account) -> Result<()> {
        account.save_to(&self.path_of(&account.fingerprint())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::tests::sample;

    fn named(name: &str) -> Account {
        Account { username: Some(name.into()), ..sample() }
    }

    fn profiles() -> (Profiles, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Profiles::at(dir.path().to_path_buf()).unwrap(), dir)
    }

    #[test]
    fn starts_empty() {
        let (profiles, _dir) = profiles();
        assert!(profiles.list().unwrap().is_empty());
        assert!(profiles.active().unwrap().is_none());
    }

    #[test]
    fn add_list_switch() {
        let (profiles, _dir) = profiles();
        let (bob, alice) = (named("bob"), named("Alice"));
        assert_eq!(profiles.add(bob.clone()).unwrap(), Added::New);
        assert_eq!(profiles.active().unwrap().unwrap().fingerprint(), bob.fingerprint());
        profiles.add(alice.clone()).unwrap();
        assert_eq!(profiles.active().unwrap().unwrap().fingerprint(), alice.fingerprint());

        let names: Vec<_> = profiles.list().unwrap().iter().map(|a| a.display_name().to_string()).collect();
        assert_eq!(names, ["Alice", "bob"]);

        profiles.set_active(&bob.fingerprint()).unwrap();
        assert_eq!(profiles.active().unwrap().unwrap().username.as_deref(), Some("bob"));
        assert!(matches!(profiles.set_active(&"ab".repeat(32)), Err(Error::NotFound(_))));
        assert!(profiles.set_active("../../etc/passwd").is_err());
    }

    #[test]
    fn importing_a_stored_key_renames_it() {
        let (profiles, _dir) = profiles();
        let original = named("old");
        profiles.add(original.clone()).unwrap();
        let again = Account { username: Some("new".into()), ..original.clone() };
        assert_eq!(profiles.add(again).unwrap(), Added::Existing);
        let all = profiles.list().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].username.as_deref(), Some("new"));
    }

    #[test]
    fn renames_persist() {
        let (profiles, _dir) = profiles();
        let mut account = named("a");
        profiles.add(account.clone()).unwrap();
        account.username = None;
        profiles.save(&account).unwrap();
        assert_eq!(profiles.active().unwrap().unwrap().display_name(), "Anonymous");
    }

    #[cfg(unix)]
    #[test]
    fn keys_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let (profiles, dir) = profiles();
        let account = sample();
        profiles.add(account.clone()).unwrap();
        let path = dir.path().join(ACCOUNTS_DIR).join(format!("{}.json", account.fingerprint()));
        assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn active_ignores_a_missing_account() {
        let (profiles, dir) = profiles();
        fs::write(dir.path().join(ACTIVE_FILE), "abcdef").unwrap();
        assert!(profiles.active().unwrap().is_none());
    }
}
