//! Platform directories for each srv role. Every path srv stores data in starts here.
use directories::ProjectDirs;
use std::{fs, path::PathBuf};

use crate::{Error, Result};

const QUALIFIER: &str = "com";
const ORG_NAME: &str = "srv-video";

/// Which side of srv the data belongs to. Each role gets its own directories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Watch,
}

impl Role {
    pub const fn app_name(self) -> &'static str {
        match self {
            Role::Host => "srv-host",
            Role::Watch => "srv-watch",
        }
    }
}

fn project_dirs(role: Role) -> Result<ProjectDirs> {
    ProjectDirs::from(QUALIFIER, ORG_NAME, role.app_name()).ok_or(Error::NoHomeDir)
}

/// Creates `dir` (and its parents) if missing, then returns it.
pub fn ensure_dir(dir: PathBuf) -> Result<PathBuf> {
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn data_dir(role: Role) -> Result<PathBuf> {
    ensure_dir(project_dirs(role)?.data_dir().to_path_buf())
}

pub fn config_dir(role: Role) -> Result<PathBuf> {
    ensure_dir(project_dirs(role)?.config_dir().to_path_buf())
}

pub fn cache_dir(role: Role) -> Result<PathBuf> {
    ensure_dir(project_dirs(role)?.cache_dir().to_path_buf())
}
