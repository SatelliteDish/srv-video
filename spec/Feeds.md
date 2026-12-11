# Feeds

**Layer 1, required.** A feed, and videos that play.

A feed is an [RSS 2.0](https://www.rssboard.org/rss-specification) document with extra elements in srv's XML namespace, `https://srv-video.org/ns/1.0`. Anything plain RSS can say is said in plain RSS, so ordinary readers work too.

## The smallest host
This file and one video, on a web server, are a complete host:

```xml
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:srv="https://srv-video.org/ns/1.0">
  <channel>
    <title>Cats</title>
    <link>https://videos.example</link>
    <description>Videos of my cats</description>
    <item>
      <title>First clip</title>
      <guid isPermaLink="false">first</guid>
      <srv:Meta>
        <srv:Title>First clip</srv:Title>
      </srv:Meta>
      <srv:sources>
        <srv:source url="https://videos.example/first.mp4" mime="video/mp4"/>
      </srv:sources>
    </item>
  </channel>
</rss>
```

The server has to support [byte ranges](#video) and [let other sites read the feed](#other-websites). Many do the first already, and the second is usually one setting.

## A feed with everything

```xml
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:srv="https://srv-video.org/ns/1.0">
  <channel>
    <title>Cats</title>
    <link>https://cats.example</link>
    <description>Videos of my cats</description>
    <image>
      <url>https://videos.example/feeds/cats/image</url>
      <title>Cats</title>
      <link>https://cats.example</link>
    </image>
    <srv:owner>
      <srv:RSAKeyValue>
        <srv:Modulus>278385696871385313188831509443378265178084856685795474425139580465340859607</srv:Modulus>
        <srv:Exponent>65537</srv:Exponent>
      </srv:RSAKeyValue>
    </srv:owner>
    <srv:access mode="teaser"/>
    <srv:related url="https://dogs.example/feeds/dogs.xml"/>
    <item>
      <title>A clip</title>
      <description>What happened on Tuesday</description>
      <guid isPermaLink="false">a1B2c3</guid>
      <pubDate>Tue, 14 Nov 2023 22:13:20 +0000</pubDate>
      <srv:Meta>
        <srv:Title>A clip</srv:Title>
        <srv:Description>What happened on Tuesday</srv:Description>
        <srv:Thumbnail>https://videos.example/thumbnail/a1B2c3</srv:Thumbnail>
        <srv:Tag>cats</srv:Tag>
        <srv:Tag>tuesday</srv:Tag>
        <srv:Related>https://dogs.example/feeds/dogs.xml#d4E5f6</srv:Related>
        <srv:Reference title="Music">https://music.example/song</srv:Reference>
      </srv:Meta>
      <srv:sources>
        <srv:source url="https://videos.example/stream/a1B2c3" mime="video/mp4" width="1280" height="720"/>
        <srv:source url="https://videos.example/stream/a1B2c3/hls" mime="application/vnd.apple.mpegurl"/>
      </srv:sources>
      <srv:comments url="https://videos.example/api/v1/videos/a1B2c3/comments"/>
      <srv:ratings url="https://videos.example/api/v1/videos/a1B2c3/rating"/>
      <srv:views url="https://videos.example/api/v1/videos/a1B2c3/views"/>
    </item>
  </channel>
</rss>
```

(The key is shortened. A real one has around 617 digits.)

## The namespace
A feed MUST declare the namespace. That's what makes it a srv feed and not any other RSS.

Clients MUST find srv's elements by their namespace. The prefix is usually `srv`, but a feed can use any other, or declare the namespace further down the document. These pages write `srv:` to mean "in srv's namespace". Element and attribute names are case-sensitive: `srv:Related` and `srv:related` are different things.

Every address in a feed MUST be a whole `http://` or `https://` URL, not a relative one.

## The channel

| Element | Required | What it is |
|---|---|---|
| `title`, `link`, `description` | Yes, by RSS | `link` and `description` can be empty |
| `image` | No | The feed's picture. Clients use its `url` |
| `srv:owner` | No | The [account](AccountsAndAccess.md#in-a-feed) behind the feed |
| `srv:access` | No | `mode` is who the feed is for: `public`, `private` or `teaser`. Absent means `public`. See [Access](AccountsAndAccess.md#feeds-for-members) |
| `srv:related` | No, repeatable | `url` is the address of another feed the creator recommends |

## Videos
Each video is an `item`. Hosts SHOULD list the newest first. An item with none of srv's elements isn't a video, so a feed can have other things in it too, such as blog posts.

| Element | Required | What it is |
|---|---|---|
| `title` | Yes | The same as `srv:Title`, for RSS readers |
| `guid` | Yes | The video's id. MUST be unique in the feed, MUST NOT change, and MUST NOT contain spaces. [Links](#links-to-a-video) use it, so `isPermaLink` SHOULD be `false` |
| `description` | No | The same as `srv:Description`, for RSS readers |
| `pubDate` | Should be there | When it was published, as RSS writes dates |
| `srv:Meta` | Yes | [About the video](#about-a-video) |
| `srv:sources` | Yes | [Where to play it](#sources) |
| `srv:comments`, `srv:ratings`, `srv:views` | No | `url` is where to find each. See [Interaction](Interaction.md) |

### About a video
These are inside `srv:Meta`. All of them are plain text, not HTML.

| Element | Required | What it is |
|---|---|---|
| `srv:Title` | Yes | Can't be empty |
| `srv:Description` | No | |
| `srv:Thumbnail` | No | The URL of a picture |
| `srv:Tag` | No, repeatable | A topic. Clients can use these to suggest similar videos |
| `srv:Related` | No, repeatable | A [link](#links-to-a-video) to another video the creator recommends |
| `srv:Reference` | No, repeatable | The URL of something mentioned: a source, a sponsor, music. `title` is required, and groups those that have the same one |

Hosts SHOULD leave an optional element out instead of writing an empty one.

### Sources
Inside `srv:sources` are one or more `srv:source` elements, each a way to play the same video.

| Attribute | Required | What it is |
|---|---|---|
| `url` | Yes | Where it is |
| `mime` | Yes | Its type, such as `video/mp4` |
| `width`, `height` | No, but both or neither | Its size in pixels, as shown |

**The first source MUST be a file with the whole video in it**, so that a simple client can play the first and ignore the rest. H.264 video and AAC audio in an MP4 play nearly everywhere, so hosts SHOULD use those.

#### Other sizes
A source with the type `application/vnd.apple.mpegurl` is an [HLS](https://www.rfc-editor.org/rfc/rfc8216) playlist that offers the video in several sizes. It has no `width` or `height`. There SHOULD be at most one.

- Its URL as it stands MUST give a multivariant playlist, with a `RESOLUTION` for each size on offer.
- With a `d` parameter added, as in `?d=1280x720`, it MUST give a media playlist of the closest size on offer. The URL might already have a query, in which case that's `&d=1280x720`.

Clients offering a choice SHOULD list the first source as the original, then only the sizes smaller than it.

## Links to a video
A video's link is its feed's address, then `#`, then its `guid`:

```text
https://videos.example/feeds/cats.xml#a1B2c3
```

This is the only kind of link to a video, for sharing and for `srv:Related`. To open one, a client fetches the feed and looks for the `guid` in it. Split at the last `#`.

Clients MUST NOT share or store a source's URL as a link to the video. It can change, and can hold [someone's access](AccountsAndAccess.md#access-tokens).

## Delivery

### Video
- A source that's a file MUST support [byte ranges](https://www.rfc-editor.org/rfc/rfc9110#name-range-requests), and answer them with `206` and `Content-Range`. Players can't skip ahead without them.
- It SHOULD answer `HEAD`, and SHOULD have an `ETag`. A client resuming a download compares the `ETag` to tell whether the file is still the same.
- A host MAY redirect to wherever the video really is, such as a CDN. Clients MUST follow redirects, including for ranges, and MUST NOT send a login to wherever they lead.
- A busy host MAY answer with `503` and `Retry-After`.

### Saving a video
A client MAY add `download=1` to the first source's query, to ask for the video as a file to save. A host that supports it sends `Content-Disposition: attachment`, with a sensible name. One that doesn't just sends the video.

### Other websites
A browser won't let a page read something on another site unless that site allows it. So that a feed can be shown on any website, hosts MUST send `Access-Control-Allow-Origin: *` on public feeds, and on HLS playlists and their segments. Pages can already play video files and show pictures without it.

Hosts SHOULD also send it on errors, so that a page can tell a private feed from a host that's down. Hosts MUST NOT allow credentials from other sites.

### Feeds
Feeds SHOULD have the type `application/rss+xml`. Clients SHOULD NOT depend on it, as file servers often get it wrong.

## Reading feeds that aren't perfect
A feed can come from any software, so clients have to put up with mistakes. One bad video shouldn't hide everything else.

| If… | Clients should… |
|---|---|
| A source has no `url` or `mime` | Ignore that source |
| A video has no sources left | Ignore that video |
| `width` or `height` is missing or isn't a number | Take the size to be unknown |
| `srv:Meta` or `srv:Title` is missing or empty | Use the item's `title` and `description`, or ignore the video if there's no `title` either |
| An optional element is empty | Treat it as absent |
| `pubDate` can't be read | Treat it as absent |
| `srv:owner` can't be read | Treat it as absent |
| `srv:access` has a mode they don't know | Treat it as `teaser`, so it's never taken to be open to everyone |
| The namespace isn't declared | Say it isn't a srv feed |

This doesn't make the mistakes valid: `srv-conformance` fails a host for any of them.

## Safety
**Feeds are untrusted.** They can be written by anyone. Clients MUST only open `http://` and `https://` addresses from a feed, and MUST NOT treat its text as HTML, or use it to name files.

Clients SHOULD also limit how much they'll read. These are the limits used here, so hosts SHOULD stay within them:

| What | Limit |
|---|---|
| A feed | 16 MiB |
| A picture | 4 MiB, as PNG, JPEG or WebP |
| A multivariant playlist | 64 KiB, and 16 sizes |
