//! Encrypts what two devices say to each other, with a key that only they have. The transfer server
//! passes it on, and can't read or change it.
use aes_gcm::{Aes256Gcm, KeyInit as _, Nonce, aead::Aead as _};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use hkdf::Hkdf;
use sha2::Sha256;

use crate::{Error, Result};

pub const KEY_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Sender,
    Receiver,
}

/// What a message is: the first byte of what's encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The receiver has the key. The rest is what it's called.
    Hello = 1,
    /// Some of the contents.
    Part = 2,
    /// The rest of the contents.
    Last = 3,
    /// The receiver has it all.
    Done = 4,
}

impl Kind {
    fn from_byte(byte: u8) -> Option<Self> {
        [Self::Hello, Self::Part, Self::Last, Self::Done].into_iter().find(|kind| *kind as u8 == byte)
    }
}

/// Encrypts, or decrypts, what one of the two devices says. Each has a key of its own, so a message can't
/// be sent back to whoever wrote it, and each message counts, so none can be repeated or left out.
pub struct Cipher {
    cipher: Aes256Gcm,
    count: u64,
}

impl Cipher {
    /// For what `role` says.
    pub fn new(role: Role, session: &str, key: &[u8; KEY_BYTES]) -> Self {
        let info = match role {
            Role::Sender => "srv-transfer-1 sender",
            Role::Receiver => "srv-transfer-1 receiver",
        };
        let mut derived = [0; 32];
        Hkdf::<Sha256>::new(Some(session.as_bytes()), key).expand(info.as_bytes(), &mut derived).expect("32 bytes is a length it can give");
        Self { cipher: Aes256Gcm::new(&derived.into()), count: 0 }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        nonce
    }

    pub fn encrypt(&mut self, kind: Kind, contents: &[u8]) -> String {
        let plain = [&[kind as u8], contents].concat();
        let nonce = self.nonce();
        BASE64.encode(self.cipher.encrypt(Nonce::from_slice(&nonce), plain.as_slice()).expect("a message is never too long to encrypt"))
    }

    pub fn decrypt(&mut self, data: &str) -> Result<(Kind, Vec<u8>)> {
        let nonce = self.nonce();
        let plain = BASE64.decode(data).ok().and_then(|data| self.cipher.decrypt(Nonce::from_slice(&nonce), data.as_slice()).ok());
        // Someone without the key, or something changed, repeated or left out on the way.
        let Some((&kind, contents)) = plain.as_deref().and_then(<[u8]>::split_first) else {
            return Err(Error::Invalid("the other device couldn't be trusted, so this stopped".into()));
        };
        let kind = Kind::from_byte(kind).ok_or_else(|| Error::Invalid("the other device said something this version doesn't understand".into()))?;
        Ok((kind, contents.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "AAAAAAAAAAAAAAAAAAAAAA";

    fn pair(role: Role) -> (Cipher, Cipher) {
        (Cipher::new(role, SESSION, &[7; 32]), Cipher::new(role, SESSION, &[7; 32]))
    }

    /// The same values as every other implementation. They're on srv-video.org/transfer.
    #[test]
    fn matches_the_published_examples() {
        let examples: serde_json::Value = serde_json::from_str(include_str!("examples.json")).unwrap();
        let key = std::array::from_fn(|i| i as u8);
        let (mut sender, mut receiver) = (Cipher::new(Role::Sender, SESSION, &key), Cipher::new(Role::Receiver, SESSION, &key));
        assert_eq!(receiver.encrypt(Kind::Hello, b"Phone"), examples["hello"]);
        assert_eq!(sender.encrypt(Kind::Part, b"Hello, "), examples["part"]);
        assert_eq!(sender.encrypt(Kind::Last, b"world"), examples["last"]);
        assert_eq!(receiver.encrypt(Kind::Done, b""), examples["done"]);
    }

    #[test]
    fn messages_work_once_in_order_and_unchanged() {
        let (mut ours, mut theirs) = pair(Role::Sender);
        let (one, two) = (ours.encrypt(Kind::Part, b"one"), ours.encrypt(Kind::Last, b"two"));
        assert_eq!(theirs.decrypt(&one).unwrap(), (Kind::Part, b"one".to_vec()));
        assert!(theirs.decrypt(&one).is_err(), "repeated");
        assert!(pair(Role::Sender).0.decrypt(&two).is_err(), "out of order");
        assert!(pair(Role::Receiver).0.decrypt(&one).is_err(), "sent back to where it came from");
        assert!(Cipher::new(Role::Sender, SESSION, &[8; 32]).decrypt(&one).is_err(), "another key");
        for bad in ["", "%%", "AAAA"] {
            assert!(pair(Role::Sender).0.decrypt(bad).is_err(), "{bad}");
        }
        let mut changed = BASE64.decode(&one).unwrap();
        changed[0] ^= 1;
        assert!(pair(Role::Sender).0.decrypt(&BASE64.encode(changed)).is_err(), "changed");
    }
}
