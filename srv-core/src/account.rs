use rsa::{
    RsaPublicKey,
    RsaPrivateKey,
};
use serde::{Serialize,Deserialize};



#[derive(Debug, Deserialize, Serialize)]
pub struct Account {
    private_key: RsaPrivateKey,
    username: Option<String>,
    pfp: Option<String>,
    description: Option<String>,
}

impl Account {
    pub fn new() -> Self {
        let mut rng = rand::thread_rng();
        Self {
            private_key: RsaPrivateKey::new(&mut rng, 2048).unwrap(),
            username: None,
            pfp: None,
            description: None,
        }
    }

    pub fn public_key(&self) -> RsaPublicKey {
        self.private_key.to_public_key()
    }
}
