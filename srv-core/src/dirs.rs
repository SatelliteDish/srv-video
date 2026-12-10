//! Platform directories for each srv role, and the file-writing helpers everything stored in
//! them goes through. Every path srv stores data in starts here.
use directories::ProjectDirs;
use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

use crate::{Error, Result};

const QUALIFIER: &str = "com";
const ORG_NAME: &str = "srv-video";

/// Which side of srv the data belongs to. Each role gets its own directories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Watch,
    /// The user's identity, shared by watching and hosting.
    User,
}

impl Role {
    pub const fn app_name(self) -> &'static str {
        match self {
            Role::Host => "srv-host",
            Role::Watch => "srv-watch",
            Role::User => "srv",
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

/// Writes `bytes` to `path` atomically: readers see the old file or the new one, never half.
/// `private` restricts the file to the current user (unix `0600`), for keys and secrets.
pub fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    #[cfg(windows)]
    if private {
        restrict_to_this_user(&tmp)?;
    }
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file); // Windows can't rename open files.
    fs::rename(tmp, path)?;
    Ok(())
}

/// Makes a folder only the current user can get into, including one that's already there, for when
/// something else writes the keys in it.
pub fn create_private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    restrict_to_this_user(path)?;
    Ok(())
}

/// Removes everyone but the current user from a file, before anything's in it. Files otherwise
/// inherit their folder's permissions, which is usually fine in a profile, but not to rely on for keys.
#[cfg(windows)]
fn restrict_to_this_user(path: &Path) -> Result<()> {
    let user = std::env::var("USERNAME").map_err(|_| std::io::Error::other("USERNAME isn't set"))?;
    let status = std::process::Command::new("icacls")
        .arg(path)
        .args(["/inheritance:r", "/grant:r"])
        // For a folder, what's put in it later gets the same.
        .arg(format!("{user}:{}", if path.is_dir() { "(OI)(CI)F" } else { "F" }))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if status.success() { Ok(()) } else { Err(std::io::Error::other("couldn't restrict who can read a private file").into()) }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn private_files_are_only_for_this_user() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key");
        write_atomic(&path, b"secret", true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"secret");
        let output = std::process::Command::new("icacls").arg(&path).output().unwrap();
        let listing = String::from_utf8_lossy(&output.stdout);
        let user = std::env::var("USERNAME").unwrap();
        assert!(listing.contains(&user), "{listing}");
        for other in ["BUILTIN\\Users", "Everyone", "Authenticated Users"] {
            assert!(!listing.contains(other), "{other} can read it: {listing}");
        }
    }
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn private_folders_are_only_for_this_user() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("a/b");
        create_private_dir(&private).unwrap();
        assert_eq!(fs::metadata(&private).unwrap().permissions().mode() & 0o777, 0o700);

        // One that was already there and open to everyone is closed.
        fs::set_permissions(&private, fs::Permissions::from_mode(0o755)).unwrap();
        create_private_dir(&private).unwrap();
        assert_eq!(fs::metadata(&private).unwrap().permissions().mode() & 0o777, 0o700);
    }
}
