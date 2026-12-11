//! Where a host keeps files: its data directory, or somewhere that speaks S3.
//!
//! A file's key is the path the database records for it, such as `videos/abc.mp4`.
use std::{fs, path::{Path, PathBuf}, time::Duration};

use crate::{Result, dirs};

/// Where a file can be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// On this machine, for this process to serve.
    File(PathBuf),
    /// A link good for a while, that needs nothing else, to send a client to.
    Url(String),
}

pub enum Blobs {
    Local(PathBuf),
    #[cfg(feature = "s3")]
    S3(super::s3::S3Store),
}

impl Blobs {
    /// Whether files are somewhere else, so ffmpeg can't get at them directly and clients can be
    /// sent to them instead of this process passing them along.
    pub fn is_remote(&self) -> bool {
        !matches!(self, Self::Local(_))
    }

    /// Where a file would be on this machine, if files are kept here at all.
    pub fn local_path(&self, key: &str) -> Option<PathBuf> {
        match self {
            Self::Local(dir) => Some(dir.join(key)),
            #[cfg(feature = "s3")]
            Self::S3(_) => None,
        }
    }

    pub fn put(&self, key: &str, bytes: &[u8], mime: &str) -> Result<()> {
        let _ = mime;
        match self {
            Self::Local(dir) => {
                let path = dir.join(key);
                dirs::ensure_dir(path.parent().expect("keys are in a folder").to_path_buf())?;
                dirs::write_atomic(&path, bytes, false)
            }
            #[cfg(feature = "s3")]
            Self::S3(store) => store.put(key, bytes, mime),
        }
    }

    /// Moves a finished file here to be kept.
    pub fn put_file(&self, key: &str, path: &Path, mime: &str) -> Result<()> {
        let _ = mime;
        match self {
            Self::Local(dir) => {
                let target = dir.join(key);
                dirs::ensure_dir(target.parent().expect("keys are in a folder").to_path_buf())?;
                Ok(fs::rename(path, target)?)
            }
            #[cfg(feature = "s3")]
            Self::S3(store) => {
                store.put_file(key, path, mime)?;
                let _ = fs::remove_file(path);
                Ok(())
            }
        }
    }

    /// Copies a file to `path` on this machine, for working on it.
    pub fn fetch_to(&self, key: &str, path: &Path) -> Result<()> {
        match self {
            Self::Local(dir) => {
                fs::copy(dir.join(key), path)?;
                Ok(())
            }
            #[cfg(feature = "s3")]
            Self::S3(store) => store.fetch_to(key, path),
        }
    }

    /// Removes a file. Rows have usually gone already, so failing here only wastes some space.
    pub fn delete(&self, key: &str) {
        match self {
            Self::Local(dir) => {
                let _ = fs::remove_file(dir.join(key));
            }
            #[cfg(feature = "s3")]
            Self::S3(store) => {
                let _ = store.delete(key);
            }
        }
    }

    /// Removes everything in a folder, in the same way.
    pub fn delete_folder(&self, folder: &str) {
        match self {
            Self::Local(dir) => {
                let _ = fs::remove_dir_all(dir.join(folder));
            }
            #[cfg(feature = "s3")]
            Self::S3(store) => {
                let _ = store.delete_folder(folder);
            }
        }
    }

    /// Where to find a file, as a link good for at least `for_at_least` if it isn't on this machine.
    pub fn locate(&self, key: &str, mime: &str, for_at_least: Duration) -> Place {
        let _ = (mime, for_at_least);
        match self {
            Self::Local(dir) => Place::File(dir.join(key)),
            #[cfg(feature = "s3")]
            Self::S3(store) => Place::Url(store.link(key, mime, for_at_least)),
        }
    }

    /// Like [`locate`](Self::locate), for saving rather than watching. `disposition` is the
    /// `Content-Disposition` to send, which is up to whoever serves it for a file on this machine.
    pub fn locate_download(&self, key: &str, mime: &str, disposition: &str, for_at_least: Duration) -> Place {
        let _ = (mime, disposition, for_at_least);
        match self {
            Self::Local(dir) => Place::File(dir.join(key)),
            #[cfg(feature = "s3")]
            Self::S3(store) => Place::Url(store.download_link(key, mime, disposition, for_at_least)),
        }
    }

    /// Links to everything in a folder that's kept elsewhere, cheaply where that's possible.
    pub fn folder_links(&self, folder: &str, mime: &str, for_at_least: Duration) -> Option<Box<dyn Fn(&str) -> String + '_>> {
        let _ = (folder, mime, for_at_least);
        match self {
            Self::Local(_) => None,
            #[cfg(feature = "s3")]
            Self::S3(store) => Some(store.folder_links(folder, mime, for_at_least)),
        }
    }

    /// Like [`locate`](Self::locate), for a HEAD request, as a link only works for what it was made
    /// for.
    pub fn locate_for_head(&self, key: &str, mime: &str, for_at_least: Duration) -> Place {
        let _ = (mime, for_at_least);
        match self {
            Self::Local(dir) => Place::File(dir.join(key)),
            #[cfg(feature = "s3")]
            Self::S3(store) => Place::Url(store.head_link(key, mime, for_at_least)),
        }
    }
}
