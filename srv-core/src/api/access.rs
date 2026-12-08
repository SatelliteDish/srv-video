//! A feed's access mode and its block/allow lists (see `host::access`). The feed's owner and
//! admins only.
pub use crate::host::access::{Access, AccessEntry, AccessLists, ListKind};
use serde::{Deserialize, Serialize};

/// `GET` [`AccessLists`]. `PUT` [`SetAccess`] changes the mode; returns [`AccessLists`].
pub const ACCESS: &str = "/api/v1/feeds/{slug}/access";
/// `PUT` the whole list as `[AccessEntry]` (`{kind}` is `block` or `allow`); returns
/// [`AccessLists`].
pub const ACCESS_LIST: &str = "/api/v1/feeds/{slug}/access/{kind}";

/// Lists can be long (imported from elsewhere), so this route takes bigger bodies.
pub const MAX_LIST_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetAccess {
    pub access: Access,
}

#[cfg(feature = "client")]
impl super::ApiClient {
    pub async fn access_lists(&self, slug: &str) -> crate::Result<AccessLists> {
        let url = self.url(&super::path(ACCESS, "{slug}", slug));
        self.authed(|http| http.get(&url)).await
    }

    pub async fn set_access(&self, slug: &str, access: Access) -> crate::Result<AccessLists> {
        let url = self.url(&super::path(ACCESS, "{slug}", slug));
        self.authed(|http| http.put(&url).json(&SetAccess { access })).await
    }

    pub async fn set_access_list(&self, slug: &str, kind: ListKind, entries: &[AccessEntry]) -> crate::Result<AccessLists> {
        let url = self.url(&super::path(ACCESS_LIST, "{slug}", slug).replace("{kind}", kind.as_str()));
        self.authed(|http| http.put(&url).json(entries)).await
    }
}
