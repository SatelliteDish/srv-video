use rsa::{RsaPrivateKey, RsaPublicKey};
use serde::{Deserialize, Serialize};

use crate::Result;

const KEY_BITS: usize = 2048;

#[derive(Debug, Deserialize, Serialize)]
pub struct Account {
    private_key: RsaPrivateKey,
    username: Option<String>,
    pfp: Option<String>,
    description: Option<String>,
}

impl Account {
    /// Generates a fresh keypair. This takes a moment.
    pub fn new() -> Result<Self> {
        Ok(Self {
            private_key: RsaPrivateKey::new(&mut rand::thread_rng(), KEY_BITS)?,
            username: None,
            pfp: None,
            description: None,
        })
    }

    pub fn public_key(&self) -> RsaPublicKey {
        self.private_key.to_public_key()
    }
}
