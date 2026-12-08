//! `<srv:RSAKeyValue><srv:Modulus/><srv:Exponent/></srv:RSAKeyValue>`, modelled on XML-DSig.
use rsa::{BigUint, RsaPublicKey, traits::PublicKeyParts as _};
use rss::extension::Extension;

use super::{FeedError, ext};

pub(super) const KEY_VALUE: &str = "RSAKeyValue";
const MODULUS: &str = "Modulus";
const EXPONENT: &str = "Exponent";

pub fn to_extension(key: &RsaPublicKey) -> Extension {
    ext::parent(
        KEY_VALUE,
        [
            ext::text(MODULUS, key.n().to_string()),
            ext::text(EXPONENT, key.e().to_string()),
        ],
    )
}

/// Takes the `srv:RSAKeyValue` element itself.
pub fn from_extension(key_value: &Extension) -> Result<RsaPublicKey, FeedError> {
    let modulus_raw = ext::required_text(&key_value.children, MODULUS)?;
    let exponent_raw = ext::required_text(&key_value.children, EXPONENT)?;
    let modulus: BigUint = ext::parse(&ext::qualified(MODULUS), &modulus_raw)?;
    let exponent: BigUint = ext::parse(&ext::qualified(EXPONENT), &exponent_raw)?;

    RsaPublicKey::new(modulus, exponent).map_err(|_| FeedError::InvalidField {
        field: ext::qualified(KEY_VALUE).into(),
        value: format!("n: '{modulus_raw}', e: '{exponent_raw}'").into(),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A small key: real accounts use 2048 bits, which is slow to generate in debug builds.
    pub fn sample() -> RsaPublicKey {
        rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 512).unwrap().to_public_key()
    }

    #[test]
    fn round_trips() {
        let key = sample();
        assert_eq!(key, from_extension(&to_extension(&key)).unwrap());
    }

    #[test]
    fn rejects_garbage_modulus() {
        let mut ext = to_extension(&sample());
        ext.children.get_mut(MODULUS).unwrap()[0].value = Some("not a number".into());
        assert!(matches!(from_extension(&ext), Err(FeedError::InvalidField { .. })));
    }
}
