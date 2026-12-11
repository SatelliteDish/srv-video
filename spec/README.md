# The srv format

srv is an open format for publishing video and following the people who make it. A creator publishes a **feed**, and anyone can follow it with any app that reads one, the way podcasts have always worked. No company sits in the middle, and nobody has to use the same software.

These pages are the format. If what you build follows them, it works with everything else that does, whatever it's written in and wherever it runs. The apps and servers in this repository are one implementation, with no special place in it.

> [!WARNING]
> **This is a draft.** It describes what the software in this repository does today, and can still change before 1.0. What's likely to is in [Open issues](OpenIssues.md).

## Who does what

- A **host** publishes feeds. It can be a server, a plugin for an existing site, a hosting service, or a folder of files.
- A **client** reads feeds. It can be an app, a website, or a script.
- An **account** is a keypair that a person keeps. Hosts know it by its fingerprint, and nobody issues it.

A client only needs a feed's address to start. The feed links to everything else.

## Layers

A host doesn't have to do everything. There are four layers, and only the first is required.

| Layer | What it adds | Required | Needs |
|---|---|---|---|
| 1. [Feeds](Feeds.md) | A feed, and videos that play | **Yes** | |
| 2. [Accounts](AccountsAndAccess.md) | Logging in, and feeds for members only | No | 1 |
| 3. [Interaction](Interaction.md) | Comments, ratings and view counts | No | 1, and 2 for anything signed |
| 4. [Management](Management.md) | Creating feeds and uploading videos from any app | No | 1 and 2 |

**A folder of files on an ordinary web server can be a complete host.** [Feeds](Feeds.md#the-smallest-host) starts with one.

Clients choose what to support too. One that only plays public feeds needs layer 1, and can ignore the rest. Clients find out what a host offers from the feed: if a video has no link to its comments, it has no comments.

## Words like MUST
MUST, MUST NOT, SHOULD and MAY mean what [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119) says they do. Anything else is explanation.

## Checking a host
[`srv-conformance`](../conformance/README.md) checks a running host from outside, over HTTP. It doesn't care what the host is made of. For the first layer, all it needs is an address:

```bash
srv-conformance --feed https://videos.example/cats.xml
```

If these pages and the suite disagree, that's a bug in one of them. Please report it.

## Versions
- The namespace, `https://srv-video.org/ns/1.0`, says which version of the feed format a feed uses.
- The API has its version in its routes: `/api/v1/`.
- Each signed message starts with its own, such as `srv-comment-v1`.

Additions don't change a version. So clients MUST ignore elements, attributes and JSON fields they don't know, and hosts MUST ignore JSON fields and query parameters they don't know.

## Why it's built this way
None of the parts are new. They're used together in a new way, which means each one is already well understood and has libraries in every language.

- **RSS for feeds.** Following people without a central service is a problem RSS solved long ago. A srv feed is an ordinary RSS feed with extra elements, so existing readers can follow one, and give notifications for it.
- **HTTPS and JSON for everything else.** Nearly anything can already speak both, so building a client or host needs no special library.
- **RSA keypairs for accounts.** There's no central service to ask who someone is, so people have to be able to prove it themselves. Signing up takes no email address, phone number or name.
- **Signed comments.** A host could change what someone wrote, so every comment carries its author's signature. Anyone can check that it was written by that key, for that video. A host can still delete or hide things, and nothing can prevent that.
- **Links in the feed.** Clients get addresses for video, comments and ratings from the feed, instead of working them out. Video can then be on a CDN, and a folder of files can be a host.
- **Recommendations by people.** Feeds and videos can link to others their creator recommends. A client can suggest things by following those links, and needs no central service that watches what people do.
