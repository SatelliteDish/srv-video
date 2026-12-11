//! Finds srv's elements by their XML namespace, whatever prefix a feed gives it.
//!
//! The `rss` crate groups extensions by prefix, and forgets any namespace declared below `<rss>`. So
//! feeds go through [`normalize`] first, which gives srv's elements the one prefix the rest of this
//! module looks for.
use quick_xml::{
    NsReader, Writer,
    events::{BytesEnd, BytesStart, Event, attributes::Attribute},
    name::{Namespace, ResolveResult},
};

use super::ext::qualified;
use crate::protocol::{EXTENSION_NAMESPACE_URL, EXTENSION_PREFIX};

pub struct Normalized {
    pub xml: Vec<u8>,
    /// Whether the feed declares srv's namespace, which is what makes it a srv feed.
    pub declared: bool,
}

/// Rewrites a feed so that the elements in srv's namespace, and no others, have its usual prefix.
/// Elements from elsewhere that would be mistaken for srv's are left out: ones using that prefix for
/// another namespace, and ones inside srv's elements, whose children are found by local name.
pub fn normalize(xml: &[u8]) -> Result<Normalized, quick_xml::Error> {
    let mut reader = NsReader::from_reader(xml);
    let mut writer = Writer::new(Vec::with_capacity(xml.len()));
    let mut declared = false;
    // How many of srv's elements this is inside.
    let mut depth = 0usize;

    loop {
        let (namespace, event) = reader.read_resolved_event()?;
        let ours = matches!(namespace, ResolveResult::Bound(Namespace(ns)) if ns == EXTENSION_NAMESPACE_URL.as_bytes());
        match event {
            Event::Start(start) => {
                declared |= declares(&start);
                if ours {
                    depth += 1;
                } else if depth > 0 || has_our_prefix(&start) {
                    reader.read_to_end(start.name())?;
                    continue;
                }
                writer.write_event(Event::Start(renamed(&start, ours)))?;
            }
            Event::Empty(start) => {
                declared |= declares(&start);
                if ours || (depth == 0 && !has_our_prefix(&start)) {
                    writer.write_event(Event::Empty(renamed(&start, ours)))?;
                }
            }
            Event::End(end) if ours => {
                depth -= 1;
                writer.write_event(Event::End(BytesEnd::new(our_name(end.local_name().as_ref()))))?;
            }
            Event::Eof => return Ok(Normalized { xml: writer.into_inner(), declared }),
            event => writer.write_event(event)?,
        }
    }
}

fn our_name(local: &[u8]) -> String {
    qualified(&String::from_utf8_lossy(local))
}

fn has_our_prefix(start: &BytesStart) -> bool {
    start.name().prefix().is_some_and(|prefix| prefix.as_ref() == EXTENSION_PREFIX.as_bytes())
}

fn is_declaration(attr: &Attribute) -> bool {
    attr.key.as_namespace_binding().is_some()
}

fn declares(start: &BytesStart) -> bool {
    start.attributes().flatten().any(|attr| is_declaration(&attr) && *attr.value == *EXTENSION_NAMESPACE_URL.as_bytes())
}

/// The element under the name it should have, without declarations of what srv's prefix means, as
/// those have been used and could now contradict it.
fn renamed(start: &BytesStart, ours: bool) -> BytesStart<'static> {
    let name = if ours { our_name(start.local_name().as_ref()) } else { String::from_utf8_lossy(start.name().as_ref()).into_owned() };
    let ours_redeclared = |attr: &Attribute| attr.key.as_ref().strip_prefix(b"xmlns:") == Some(EXTENSION_PREFIX.as_bytes());
    let mut renamed = BytesStart::new(name);
    renamed.extend_attributes(start.attributes().flatten().filter(|attr| !ours_redeclared(attr)));
    renamed
}
