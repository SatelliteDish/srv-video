//! Shared logic for every srv binary.
//!
//! - [`feed`]: the feed format itself (pure codec, no I/O)
//! - [`protocol`]: constants hosts and clients must agree on
//! - [`host`] (feature `host`): a host's feed store, videos and config
//! - [`api`] (feature `host`; client with `client`): the host management API
//! - [`watch`] (feature `watch`): a viewer's follows and feed fetching
//! - [`transfer`] (feature `transfer`): passing settings between someone's own devices
//! - [`dirs`], [`db`], [`error`]: plumbing shared by both roles
pub mod account;
#[cfg(feature = "sqlite")]
pub mod db;
pub mod dirs;
pub mod error;
pub mod feed;
pub mod protocol;

#[cfg(feature = "host")]
pub mod api;
#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "transfer")]
pub mod transfer;
#[cfg(feature = "watch")]
pub mod watch;

pub use error::{Error, Result};

/// Identifies the source this was built from (srv-core, srv-server and srv-daemon), or the version of a
/// release. Two programs with the same id were built from the same code.
pub const BUILD_ID: &str = env!("SRV_BUILD_ID");

/// Seconds since the Unix epoch. Every stored timestamp uses this.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Milliseconds since the Unix epoch, for ordering things that can happen within a second.
pub fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
