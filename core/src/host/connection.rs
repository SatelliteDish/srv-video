//! Which host this person manages from the GUI: the one on this computer, or a remote one by URL.
//! Saved in the user's config so it's remembered between runs.
use serde::{Deserialize, Serialize};
use std::fs;

use crate::{
    Result,
    dirs::{self, Role},
};

const FILE: &str = "gui.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "url", rename_all = "snake_case")]
pub enum Connection {
    /// The daemon on this computer: the GUI can start and stop it, and edit its config.
    #[default]
    Local,
    /// A host elsewhere, reached over https. Managed only through its API.
    Remote(String),
}

impl Connection {
    pub fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }

    /// The saved connection, or [`Connection::Local`] if none (or it can't be read).
    pub fn load() -> Self {
        let read = || -> Result<Option<Self>> {
            let path = dirs::config_dir(Role::User)?.join(FILE);
            if !path.try_exists()? {
                return Ok(None);
            }
            Ok(Some(serde_json::from_slice(&fs::read(path)?)?))
        };
        read().ok().flatten().unwrap_or_default()
    }

    /// Whether someone chose which host to manage, rather than it being the default.
    pub fn is_chosen() -> bool {
        dirs::config_dir(Role::User).is_ok_and(|dir| dir.join(FILE).exists())
    }

    pub fn save(&self) -> Result<()> {
        dirs::write_atomic(&dirs::config_dir(Role::User)?.join(FILE), &serde_json::to_vec_pretty(self)?, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_readably() {
        assert_eq!(serde_json::to_string(&Connection::Local).unwrap(), r#"{"kind":"local"}"#);
        let remote = Connection::Remote("https://v.example".into());
        let json = serde_json::to_string(&remote).unwrap();
        assert_eq!(json, r#"{"kind":"remote","url":"https://v.example"}"#);
        assert_eq!(serde_json::from_str::<Connection>(&json).unwrap(), remote);
    }
}
