//! An account is an RSA keypair plus an optional username. The key is the identity:
//! its [`fingerprint`] identifies the account everywhere, and signing a challenge with it is
//! how you prove you own it (see `api::auth`).
//!
//! A computer can hold several accounts; [`profiles`] stores them and tracks which is active.
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use rsa::{
    RsaPrivateKey, RsaPublicKey,
    pkcs8::{DecodePrivateKey as _, DecodePublicKey as _, EncodePrivateKey as _, EncodePublicKey as _, LineEnding},
    pss::{BlindedSigningKey, Signature, VerifyingKey},
    signature::{RandomizedSigner as _, SignatureEncoding as _, Verifier as _},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{fs, path::Path};

use crate::{Error, Result, dirs};

pub mod profiles;

pub use profiles::Profiles;

const KEY_BITS: usize = 2048;
/// Shown (and sent with comments) for accounts without a username.
pub const ANONYMOUS: &str = "Anonymous";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    #[serde(with = "private_key_pem")]
    private_key: RsaPrivateKey,
    /// The only profile field. Anything richer (pictures, bios) would need hosting, which most
    /// viewers won't have. Hosts learn it from your comments.
    pub username: Option<String>,
}

impl Account {
    /// Generates a fresh keypair. This takes a moment.
    pub fn new() -> Result<Self> {
        Ok(Self::from_key(RsaPrivateKey::new(&mut rand::thread_rng(), KEY_BITS)?))
    }

    pub fn from_key(private_key: RsaPrivateKey) -> Self {
        Self { private_key, username: None }
    }

    /// The active account, creating and activating one if this computer has none. For the
    /// CLI tools; the GUI lets you create or import one instead.
    pub fn load_or_create() -> Result<Self> {
        let profiles = Profiles::open()?;
        if let Some(account) = profiles.active()? {
            return Ok(account);
        }
        let account = Self::new()?;
        profiles.add(account.clone())?;
        Ok(account)
    }

    /// Saves changes (a new username) to this account's profile.
    pub fn save(&self) -> Result<()> {
        Profiles::open()?.save(self)
    }

    /// The username, or [`ANONYMOUS`].
    pub fn display_name(&self) -> &str {
        self.username.as_deref().unwrap_or(ANONYMOUS)
    }

    // TODO: passphrase-encrypt the key at rest (encrypted PKCS#8).
    pub(crate) fn load_from(path: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }

    pub(crate) fn save_to(&self, path: &Path) -> Result<()> {
        dirs::write_atomic(path, &serde_json::to_vec_pretty(self)?, true)
    }

    pub fn public_key(&self) -> RsaPublicKey {
        self.private_key.to_public_key()
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.public_key())
    }

    /// RSASSA-PSS with SHA-256, base64-encoded.
    pub fn sign(&self, message: &[u8]) -> String {
        let key = BlindedSigningKey::<Sha256>::new(self.private_key.clone());
        BASE64.encode(key.sign_with_rng(&mut rand::thread_rng(), message).to_vec())
    }

    /// The private key as PKCS#8 PEM, for backing up or moving the account.
    pub fn export_private_key(&self) -> Result<String> {
        Ok(self.private_key.to_pkcs8_pem(LineEnding::LF).map_err(invalid_key)?.to_string())
    }

    pub fn import_private_key(pem: &str) -> Result<Self> {
        Ok(Self::from_key(RsaPrivateKey::from_pkcs8_pem(pem).map_err(invalid_key)?))
    }
}

/// Hex SHA-256 of the key's SubjectPublicKeyInfo DER. The stable id of an account.
pub fn fingerprint(key: &RsaPublicKey) -> String {
    let der = key.to_public_key_der().expect("RSA public keys always encode");
    Sha256::digest(der.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// A short form for display, like `3f2a…c91d`.
pub fn short_fingerprint(fingerprint: &str) -> String {
    match (fingerprint.get(..4), fingerprint.get(fingerprint.len().saturating_sub(4)..)) {
        (Some(head), Some(tail)) if fingerprint.len() > 8 => format!("{head}…{tail}"),
        _ => fingerprint.to_string(),
    }
}

/// Checks a signature made by [`Account::sign`].
pub fn verify(key: &RsaPublicKey, message: &[u8], signature_b64: &str) -> bool {
    let Ok(bytes) = BASE64.decode(signature_b64) else { return false };
    let Ok(signature) = Signature::try_from(bytes.as_slice()) else { return false };
    VerifyingKey::<Sha256>::new(key.clone()).verify(message, &signature).is_ok()
}

/// SPKI PEM, the form public keys travel in over the API.
pub fn public_key_to_pem(key: &RsaPublicKey) -> String {
    key.to_public_key_pem(LineEnding::LF).expect("RSA public keys always encode")
}

pub fn public_key_from_pem(pem: &str) -> Result<RsaPublicKey> {
    RsaPublicKey::from_public_key_pem(pem).map_err(invalid_key)
}

fn invalid_key(e: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("invalid key: {e}"))
}

mod private_key_pem {
    use rsa::{
        RsaPrivateKey,
        pkcs8::{DecodePrivateKey as _, EncodePrivateKey as _, LineEnding},
    };
    use serde::{Deserialize as _, Deserializer, Serializer, de, ser};

    pub fn serialize<S: Serializer>(key: &RsaPrivateKey, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&key.to_pkcs8_pem(LineEnding::LF).map_err(ser::Error::custom)?)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<RsaPrivateKey, D::Error> {
        RsaPrivateKey::from_pkcs8_pem(&String::deserialize(d)?).map_err(de::Error::custom)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small key: real accounts use 2048 bits, which is slow to generate in debug builds.
    /// (1024 is the smallest that fits a PSS/SHA-256 signature.)
    pub fn sample() -> Account {
        Account::from_key(RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap())
    }

    pub fn sample_named(name: &str) -> Account {
        Account { username: Some(name.into()), ..sample() }
    }

    #[test]
    fn signatures_verify_only_for_the_signer_and_message() {
        let (alice, bob) = (sample(), sample());
        let sig = alice.sign(b"hello");
        assert!(verify(&alice.public_key(), b"hello", &sig));
        assert!(!verify(&alice.public_key(), b"hellp", &sig));
        assert!(!verify(&bob.public_key(), b"hello", &sig));
        assert!(!verify(&alice.public_key(), b"hello", "not base64!"));
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("account.json");
        let mut account = sample();
        account.username = Some("me".into());
        account.save_to(&path).unwrap();

        let loaded = Account::load_from(&path).unwrap();
        assert_eq!(loaded.fingerprint(), account.fingerprint());
        assert_eq!(loaded.username.as_deref(), Some("me"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn keys_round_trip_through_pem() {
        let account = sample();
        let public = public_key_from_pem(&public_key_to_pem(&account.public_key())).unwrap();
        assert_eq!(fingerprint(&public), account.fingerprint());
        let imported = Account::import_private_key(&account.export_private_key().unwrap()).unwrap();
        assert_eq!(imported.fingerprint(), account.fingerprint());
    }

    #[test]
    fn fingerprints_are_stable_hex() {
        let account = sample();
        assert_eq!(account.fingerprint(), account.fingerprint());
        assert_eq!(account.fingerprint().len(), 64);
        assert_eq!(short_fingerprint("0123456789abcdef"), "0123…cdef");
    }
}
