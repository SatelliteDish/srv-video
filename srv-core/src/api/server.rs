//! Server health, status and shutdown.
use serde::{Deserialize, Serialize};

/// Unauthenticated: is a srv host answering here?
pub const HEALTH: &str = "/api/v1/health";
/// Admins only.
pub const STATUS: &str = "/api/v1/server";
/// Admins only. Stops the daemon after responding.
pub const SHUTDOWN: &str = "/api/v1/server/shutdown";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub version: String,
    pub uptime_secs: u64,
    /// The server's [`BUILD_ID`](crate::BUILD_ID). Empty from servers that don't report one.
    #[serde(default)]
    pub build: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerStatus {
    pub version: String,
    pub uptime_secs: u64,
    pub pid: u32,
    pub public_url: String,
    pub bind: String,
    pub port: u16,
    pub feeds: u64,
    pub videos: u64,
}

#[cfg(feature = "client")]
impl super::ApiClient {
    pub async fn health(&self) -> crate::Result<Health> {
        super::client::parse(self.http().get(self.url(HEALTH)).send().await?).await
    }

    pub async fn status(&self) -> crate::Result<ServerStatus> {
        self.authed(|http| http.get(self.url(STATUS))).await
    }

    pub async fn shutdown(&self) -> crate::Result<()> {
        self.authed(|http| http.post(self.url(SHUTDOWN))).await
    }
}
