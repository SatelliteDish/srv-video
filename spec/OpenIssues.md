# Open issues

What's likely to change before the format is 1.0, and why. The other pages describe what works today. If you're building something and one of these gets in your way, please say so.

## Feeds

**Other sizes need a server.** An [HLS source](Feeds.md#other-sizes) has to understand `d`, so a folder of files can only offer the original. Clients could follow the links in the multivariant playlist instead, which any file server can give them.

**The owner's key is in decimal.** `srv:RSAKeyValue` is modelled on [XML-DSig](https://www.w3.org/TR/xmldsig-core/#sec-RSAKeyValue), which uses base64. PEM is used everywhere else in the format, and would save clients from putting a key together by hand.

**Names are in two styles.** Some elements are capitalised (`srv:Meta`, `srv:Title`) and others aren't (`srv:sources`, `srv:comments`). `srv:Related` and `srv:related` mean different things.

## Interaction

**Two addresses have to be built.** Deleting or rating a comment uses a fixed route under the base URL, where everything else about a video is linked to from the feed. Each comment could have links of its own.

## Management

**Server status is about one kind of server.** `/api/v1/server` includes a process id and a port, which mean nothing for a host that isn't a single program.
