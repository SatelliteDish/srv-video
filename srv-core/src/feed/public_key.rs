use rsa::{
    BigUint, RsaPublicKey, traits::PublicKeyParts as _,
};
use rss::extension::Extension;
use std::collections::BTreeMap;

use crate::feed::FeedError;

use super::EXTENSION_PREFIX;

pub fn public_key_to_extension(key: RsaPublicKey) -> BTreeMap<String, Vec<Extension>> {
    BTreeMap::from([
        (
            format!("{EXTENSION_PREFIX}:RSAKeyValue"),
            vec![Extension {
                name: format!("{EXTENSION_PREFIX}:RSAKeyValue"),
                value: None,
                attrs: BTreeMap::new(),
                children: BTreeMap::from([
                    (
                        format!("{EXTENSION_PREFIX}:Modulus"),
                        vec![Extension {
                            name: format!("{EXTENSION_PREFIX}:Modulus"),
                            value: Some(key.n().to_string()),
                            attrs: BTreeMap::new(),
                            children: BTreeMap::new(),
                        }],
                    ),
                    (
                        format!("{EXTENSION_PREFIX}:Exponent"),
                        vec![Extension {
                            name: format!("{EXTENSION_PREFIX}:Exponent"),
                            value: Some(key.e().to_string()),
                            attrs: BTreeMap::new(),
                            children: BTreeMap::new(),
                        }],
                    ),
                ]),
            }]
        ),
    ])
}

pub fn extension_to_public_key(ext: Extension) -> Result<RsaPublicKey, FeedError> {
    let key_parts_raw = ext.children.get(&format!("{EXTENSION_PREFIX}:RSAKeyValue"))
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:RSAKeyValue")))?
        .get(0)
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:RSAKeyValue")))?;

    let modulus_raw = &key_parts_raw.children.get(&format!("{EXTENSION_PREFIX}:Modulus"))
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:Modulus")))?
        .get(0)
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:Modulus")))?
        .value.clone()
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:Modulus")))?;
    let modulus = modulus_raw.parse::<BigUint>()
        .map_err(|_| FeedError::InvalidField {
            field: format!("{EXTENSION_PREFIX}:Modulus"),
            value: modulus_raw.to_string(),
        })?;

    let exponent_raw = key_parts_raw.children.get(&format!("{EXTENSION_PREFIX}:Exponent"))
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:Exponent")))?
        .get(0)
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:Exponent")))?
        .value.clone()
        .ok_or(FeedError::MissingRequiredField(format!("{EXTENSION_PREFIX}:Exponent")))?;
    let exponent = exponent_raw.parse::<BigUint>()
        .map_err(|_| FeedError::InvalidField {
            field: format!("{EXTENSION_PREFIX}:Exponent"),
            value: exponent_raw.to_string(),
        })?;

    Ok(
        RsaPublicKey::new(modulus, exponent)
        .map_err(|_| FeedError::InvalidField {
            field: format!("{EXTENSION_PREFIX}:RSAKeyValue"),
            value: format!("n: '{modulus_raw}', e: '{exponent_raw}'"),
        })?
    )
}
