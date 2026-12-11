# Feed format

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

A feed is RSS 2.0 plus elements in the `srv:` namespace (`https://srv-video.org/ns/1.0`). Core fields stay in standard RSS, so plain RSS readers still work, and the extensions add what video clients need. This module is a pure codec: each type converts to and from its `rss` form beside its own definition.

## Example

```xml
<rss version="2.0" xmlns:srv="https://srv-video.org/ns/1.0">
  <channel>
    <title>Cats</title>
    <link></link>
    <description></description>
    <srv:owner>
      <srv:RSAKeyValue>
        <srv:Exponent>65537</srv:Exponent>
        <srv:Modulus>2615…</srv:Modulus>
      </srv:RSAKeyValue>
    </srv:owner>
    <item>
      <title>A clip</title>
      <guid isPermaLink="false">a1B2c3</guid>
      <pubDate>Tue, 14 Nov 2023 22:13:20 +0000</pubDate>
      <srv:Meta>
        <srv:Title>A clip</srv:Title>
      </srv:Meta>
      <srv:comments url="https://host/api/v1/videos/a1B2c3/comments"></srv:comments>
      <srv:ratings url="https://host/api/v1/videos/a1B2c3/rating"></srv:ratings>
      <srv:sources>
        <srv:source url="https://host/stream/a1B2c3" mime="video/mp4" width="1280" height="720"></srv:source>
        <srv:source url="https://host/stream/a1B2c3/hls" mime="application/vnd.apple.mpegurl"></srv:source>
      </srv:sources>
      <srv:views url="https://host/api/v1/videos/a1B2c3/views"></srv:views>
    </item>
  </channel>
</rss>
```

## Dates
`<pubDate>` is when a video was uploaded. It's plain RSS, so any reader can use it. It's optional: feeds made before hosts wrote it don't have one, and a date that can't be read counts as none rather than failing the feed.

## Video metadata
Listed in `srv:Meta`.


| Element | Required | Notes |
|---|---|---|
| `Title` | Yes | Mirrored to the item's `<title>` |
| `Description` | No | Mirrored to the item's `<description>` |
| `Thumbnail` | No | A URL |
| `Tag` | No, repeatable | Recommendations match on these |
| `Related` | No, repeatable | `feed#id` links, see below |
| `Reference` | No, repeatable | A URL, with a `title` attribute grouping them |

### Empty elements
An element with empty text comes back from the XML parser with no value. Hosts don't write these, and the parser treats optional and repeated ones as absent. It matters that readers tolerate them: one failed post makes `Feed::from_xml` reject the whole feed. `Title` stays required.

## Sources
Listed in `srv:sources`.


- **The first source is always the full video.** Simple clients take `src_set.first()`, so it has to be directly playable.
- **A source with the HLS MIME type is dynamic.** See `VideoSource::is_dynamic`. It has no dimensions, and it takes a `d=<WIDTH>x<HEIGHT>` query (`at_dimensions`) to pick a size. Without `d` it returns a multivariant playlist listing the sizes on offer. Clients read it with `fetch_resolutions` and build their options with `qualities`.
- **URLs may carry `?access=<token>`.** Members-only feeds get them per account. Never store or share these.

## Links
A video's link is `<feed URL>#<guid>` (`VideoRef`). `Related` uses this form and clients accept it wherever a feed URL goes, and `VideoPost::link` builds one. A post needs a guid without whitespace to have a link. Hosts always set the guid to the video id, but other feeds might not, and such posts simply can't be linked to.

## Access mode
The channel carries `<srv:access mode="…"/>`, absent when public, so clients know when to sign in. See [[AccessControl]].
