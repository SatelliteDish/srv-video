use rsa::{BigUint, RsaPublicKey, traits::PublicKeyParts as _};
use rss::extension::Extension;
use std::collections::BTreeMap;

use crate::feed::FeedError;
use super::EXTENSION_PREFIX;

// Map keys use local names (no prefix), matching what the rss parser produces.
// Extension.name keeps the qualified name.
const KEY_VALUE: &str = "RSAKeyValue";
const MODULUS: &str = "Modulus";
const EXPONENT: &str = "Exponent";

fn leaf(local: &str, value: String) -> (String, Vec<Extension>) {
    (
        local.to_string(),
        vec![Extension {
            name: format!("{EXTENSION_PREFIX}:{local}"),
            value: Some(value),
            attrs: BTreeMap::new(),
            children: BTreeMap::new(),
        }],
    )
}

/// Returns the children map for the `srv:owner` extension.
pub fn public_key_to_extension(key: RsaPublicKey) -> BTreeMap<String, Vec<Extension>> {
    BTreeMap::from([(
        KEY_VALUE.to_string(),
        vec![Extension {
            name: format!("{EXTENSION_PREFIX}:{KEY_VALUE}"),
            value: None,
            attrs: BTreeMap::new(),
            children: BTreeMap::from([
                leaf(MODULUS, key.n().to_string()),
                leaf(EXPONENT, key.e().to_string()),
            ]),
        }],
    )])
}

fn child_value(ext: &Extension, local: &str) -> Result<String, FeedError> {
    let missing = || FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:{local}").into());
    ext.children
        .get(local)
        .and_then(|v| v.first())
        .and_then(|e| e.value.clone())
        .ok_or_else(missing)
}

/// Takes the `srv:RSAKeyValue` extension itself.
pub fn extension_to_public_key(ext: Extension) -> Result<RsaPublicKey, FeedError> {
    let modulus_raw = child_value(&ext, MODULUS)?;
    let modulus = modulus_raw.parse::<BigUint>().map_err(|_| FeedError::InvalidField {
        field: format!("{EXTENSION_PREFIX}:{MODULUS}").into(),
        value: modulus_raw.clone().into(),
    })?;

    let exponent_raw = child_value(&ext, EXPONENT)?;
    let exponent = exponent_raw.parse::<BigUint>().map_err(|_| FeedError::InvalidField {
        field: format!("{EXTENSION_PREFIX}:{EXPONENT}").into(),
        value: exponent_raw.clone().into(),
    })?;

    RsaPublicKey::new(modulus, exponent).map_err(|_| FeedError::InvalidField {
        field: format!("{EXTENSION_PREFIX}:{KEY_VALUE}").into(),
        value: format!("n: '{modulus_raw}', e: '{exponent_raw}'").into(),
    })
}
