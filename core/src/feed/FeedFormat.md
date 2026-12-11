# Feed codec

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

How this crate reads and writes feeds. **What a feed has to contain is in the spec: [[spec/Feeds|Feeds]].** Change that first, then this.

This module is a pure codec, with no files or network. Each type converts to and from its `rss` form beside its own definition, and everything in srv's namespace goes through `ext.rs`.

## Reading
1. **`namespace.rs`** goes over the XML and gives srv's elements the prefix `srv:`, whatever the feed called them. The `rss` crate groups extensions by prefix, and forgets any namespace declared below `<rss>`, so it can't do this itself.
2. **`rss`** parses the result.
3. **Each type's `read`** takes what it can, and notes anything wrong in a list of `Problems`.

`Feed::from_xml` ignores the problems, which is what clients want. `Feed::from_xml_with_problems` gives them too, and is what `srv-conformance` uses, so that being lenient here doesn't hide mistakes in what a host writes.

## Writing
Empty text doesn't survive XML: it comes back as an element with no value. So optional elements are left out when they're empty.

## Sources
- `VideoSource::is_dynamic` is whether a source is HLS, and `at_dimensions` asks it for a size.
- `fetch_resolutions` in `core/src/watch/fetch.rs` reads the sizes on offer, and `qualities` turns them into what people pick from.

## Links
`VideoRef` is a link to a video, and `VideoPost::link` makes one. A post whose guid is missing or has spaces in it can't be linked to.

## Other copies
The phone app and the React package each have this in TypeScript: `feed.ts` and `namespace.ts` in `apps/mobile/src/protocol`, and `parse.ts` and `namespace.ts` in `packages/react/src`. Their tests use the same feeds as the ones here, so keep those in step.
