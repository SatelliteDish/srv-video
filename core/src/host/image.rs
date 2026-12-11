//! Images a host stores and serves itself: video thumbnails and feed pictures.
use super::blob::Blobs;
use crate::{Error, Result, protocol::MAX_IMAGE_BYTES};

/// A supported image format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    pub mime: &'static str,
    pub ext: &'static str,
}

/// Identifies an image by its magic bytes. Extensions lie; headers don't.
pub fn sniff(head: &[u8]) -> Option<Kind> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind { mime: "image/png", ext: "png" })
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Kind { mime: "image/jpeg", ext: "jpg" })
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some(Kind { mime: "image/webp", ext: "webp" })
    } else {
        None
    }
}

/// Checks `bytes` is an image viewers will accept. `what` names it in errors ("thumbnail").
pub fn validate(bytes: &[u8], what: &str) -> Result<Kind> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(Error::Invalid(format!("the {what} is larger than {} MiB", MAX_IMAGE_BYTES / (1024 * 1024))));
    }
    sniff(bytes).ok_or_else(|| Error::Invalid(format!("unsupported {what} type: use PNG, JPEG or WebP")))
}

/// Keeps the image as `<dir>/<name>.<ext>`, returning that key (what the database stores).
pub fn store(blobs: &Blobs, dir: &str, name: &str, bytes: &[u8], kind: Kind) -> Result<String> {
    let key = format!("{dir}/{name}.{}", kind.ext);
    blobs.put(&key, bytes, kind.mime)?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_and_validates() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest").unwrap().mime, "image/png");
        assert_eq!(sniff(b"\xFF\xD8\xFF\xE0").unwrap().ext, "jpg");
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 ").unwrap().ext, "webp");
        assert_eq!(sniff(b"GIF89a"), None);

        assert!(validate(b"GIF89a", "thumbnail").is_err());
        let mut huge = b"\x89PNG\r\n\x1a\n".to_vec();
        huge.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(validate(&huge, "thumbnail").is_err());
    }
}
