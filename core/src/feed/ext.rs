//! Building and reading `srv:` RSS extension elements.
//!
//! Every element in the srv namespace goes through these helpers, so the naming convention
//! lives in one place. It matches what the `rss` parser produces:
//! - map keys are **local** names (`"Title"`)
//! - [`Extension::name`] is the **qualified** name (`"srv:Title"`), which is what gets written
use rss::extension::{Extension, ExtensionMap};
use std::collections::BTreeMap;

use super::FeedError;
use crate::protocol::EXTENSION_PREFIX;

/// Children of an extension element, keyed by local name.
pub type Children = BTreeMap<String, Vec<Extension>>;

pub fn qualified(local: &str) -> String {
    format!("{EXTENSION_PREFIX}:{local}")
}

fn local_name(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, local)| local)
}

// ---- Building ----

/// An empty `srv:<local>` element.
pub fn element(local: &str) -> Extension {
    Extension { name: qualified(local), ..Default::default() }
}

/// `<srv:local>value</srv:local>`
pub fn text(local: &str, value: impl Into<String>) -> Extension {
    Extension { value: Some(value.into()), ..element(local) }
}

/// `<srv:local key="value" ... />`
pub fn with_attrs<K: Into<String>, V: Into<String>>(
    local: &str,
    attrs: impl IntoIterator<Item = (K, V)>,
) -> Extension {
    Extension {
        attrs: attrs.into_iter().map(|(k, v)| (k.into(), v.into())).collect(),
        ..element(local)
    }
}

/// `<srv:local>children...</srv:local>`
pub fn parent(local: &str, children: impl IntoIterator<Item = Extension>) -> Extension {
    Extension { children: group(children), ..element(local) }
}

/// Groups extensions by local name, the shape both `children` and the per-namespace map use.
pub fn group(exts: impl IntoIterator<Item = Extension>) -> Children {
    let mut map = Children::new();
    for ext in exts {
        map.entry(local_name(&ext.name).to_string()).or_default().push(ext);
    }
    map
}

/// Wraps srv elements into the namespace-keyed map that `Channel`/`Item` hold.
pub fn into_extension_map(exts: impl IntoIterator<Item = Extension>) -> ExtensionMap {
    ExtensionMap::from([(EXTENSION_PREFIX.to_string(), group(exts))])
}

// ---- Reading ----

/// What was wrong with a feed, but not wrong enough to refuse it.
pub type Problems = Vec<FeedError>;

/// `result`'s value, or none if it's an error, which is noted in `problems`.
pub fn noted<T>(result: Result<T, FeedError>, problems: &mut Problems) -> Option<T> {
    result.map_err(|problem| problems.push(problem)).ok()
}

/// The srv elements of a `Channel`/`Item`, if it has any.
pub fn srv_elements(map: &ExtensionMap) -> Option<&Children> {
    map.get(EXTENSION_PREFIX)
}

pub fn first<'a>(map: &'a Children, local: &str) -> Option<&'a Extension> {
    map.get(local).and_then(|v| v.first())
}

pub fn all<'a>(map: &'a Children, local: &str) -> &'a [Extension] {
    map.get(local).map_or(&[], Vec::as_slice)
}

pub fn require<'a>(map: &'a Children, local: &str) -> Result<&'a Extension, FeedError> {
    first(map, local).ok_or_else(|| FeedError::MissingRequiredField(qualified(local).into()))
}

/// The element's text, which must be present.
pub fn value_of(ext: &Extension) -> Result<String, FeedError> {
    ext.value.clone().ok_or_else(|| FeedError::InvalidField {
        field: ext.name.clone().into(),
        value: "(empty)".into(),
    })
}

pub fn required_text(map: &Children, local: &str) -> Result<String, FeedError> {
    value_of(require(map, local)?)
}

/// The element's text, if it has any. An empty optional element is the same as a missing one,
/// so it can't make a whole feed unreadable.
pub fn optional_text(map: &Children, local: &str) -> Option<String> {
    first(map, local).and_then(|e| e.value.clone()).filter(|v| !v.is_empty())
}

/// The text of every such element, skipping empty ones.
pub fn all_text(map: &Children, local: &str) -> Vec<String> {
    all(map, local).iter().filter_map(|e| e.value.clone()).filter(|v| !v.is_empty()).collect()
}

pub fn required_attr(ext: &Extension, key: &str) -> Result<String, FeedError> {
    ext.attrs.get(key).cloned().ok_or_else(|| {
        FeedError::MissingRequiredField(format!("{}[{key}]", ext.name).into())
    })
}

/// Parses `raw` as `T`, reporting `field` on failure.
pub fn parse<T: std::str::FromStr>(field: &str, raw: &str) -> Result<T, FeedError> {
    raw.parse().map_err(|_| FeedError::InvalidField {
        field: field.to_string().into(),
        value: raw.to_string().into(),
    })
}
