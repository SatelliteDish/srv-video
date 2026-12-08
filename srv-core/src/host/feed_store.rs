//! The feed this host publishes, stored as XML in the data dir.
// TODO: support multiple feeds per host.
use std::{fs, path::PathBuf};

use super::HostConfig;
use crate::{Error, Result, feed::Feed};

pub fn path(config: &HostConfig) -> Result<PathBuf> {
    Ok(config.data_dir()?.join(&config.feed_file))
}

pub fn exists(config: &HostConfig) -> Result<bool> {
    Ok(path(config)?.try_exists()?)
}

pub fn load(config: &HostConfig) -> Result<Feed> {
    let path = path(config)?;
    if !path.try_exists()? {
        return Err(Error::NotFound(format!(
            "no feed at {} (create one with `srv-host feed create`)",
            path.display()
        )));
    }
    Ok(Feed::from_xml(&fs::read(&path)?)?)
}

/// Writes atomically, so the daemon never serves a half-written feed.
pub fn save(config: &HostConfig, feed: Feed) -> Result<()> {
    let path = path(config)?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, feed.to_xml()?)?;
    fs::rename(tmp, path)?;
    Ok(())
}
