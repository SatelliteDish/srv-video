use rsa::{
    BigUint, RsaPublicKey, traits::PublicKeyParts as _,
};
use rss::extension::Extension;
use const_format::concatcp;
use std::{
    collections::BTreeMap,
};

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
    let key_parts_raw = ext.children.get(concatcp![EXTENSION_PREFIX,":RSAKeyValue"])
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":RSAKeyValue"].into()))?
        .get(0)
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":RSAKeyValue"].into()))?;

    let modulus_raw = &key_parts_raw.children.get(concatcp![EXTENSION_PREFIX,":Modulus"])
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":Modulus"].into()))?
        .get(0)
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":Modulus"].into()))?
        .value.clone()
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":Modulus"].into()))?;
    let modulus = modulus_raw.parse::<BigUint>()
        .map_err(|_| FeedError::InvalidField {
            field:  concatcp![EXTENSION_PREFIX,":Modulus"].into(),
            value: modulus_raw.to_owned().into(),
        })?;

    let exponent_raw = key_parts_raw.children.get(&format!("{EXTENSION_PREFIX}:Exponent"))
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":Exponent"].into()))?
        .get(0)
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":Exponent"].into()))?
        .value.clone()
        .ok_or(FeedError::MissingRequiredField(concatcp![EXTENSION_PREFIX,":Exponent"].into()))?;
    let exponent = exponent_raw.parse::<BigUint>()
        .map_err(|_| FeedError::InvalidField {
            field: concatcp![EXTENSION_PREFIX,":Exponent"].into(),
            value: exponent_raw.to_owned().into(),
        })?;

    Ok(
        RsaPublicKey::new(modulus, exponent)
        .map_err(|_| FeedError::InvalidField {
            field: concatcp![EXTENSION_PREFIX,":RSAKeyValue"].into(),
            value: format!("n: '{modulus_raw}', e: '{exponent_raw}'").into(),
        })?
    )
}
