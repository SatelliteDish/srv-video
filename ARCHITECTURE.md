# Architecture

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

How the pieces of srv fit together. New here? Read this, then [[CONTRIBUTING]].

## The crates

```mermaid
flowchart TD
  gui[srv-gui] --> core[srv-core]
  watch[srv-watch] --> core
  host[srv-host] --> core
  daemon[srv-daemon] --> server[srv-server]
  server --> core
  gui -- HTTP API --> daemon
  watch -- HTTP API --> daemon
  gui -. starts .-> daemon
  host -. starts .-> daemon
  host --> cli[srv-cli]
  watch --> cli
  mobile[srv-mobile] -- HTTP API --> daemon
  react[srv-react] -- feeds and video --> daemon
```

| Crate | Role | Docs |
|---|---|---|
| `srv-core` | The spec and all shared logic: feed format, routes, host store, viewer logic | [[srv-core/README]] |
| `srv-server` | The server as a library: public feeds and video, plus the API | [[srv-server/README]] |
| `srv-daemon` | That server as a program of its own | [[srv-daemon/README]] |
| `srv-actix` | Mounts that server inside an Actix Web app | [[srv-actix/README]] |
| `srv-node` | Mounts that server inside a Node app, for Express and Next.js | [[srv-node/README]] |
| `srv-aws`, `srv-convert` | That server on AWS, in Lambda or a container, and conversions as a task of their own | [[srv-cdk/README]] |
| `srv-conformance` | Checks any host speaks the API, from outside | [[srv-conformance/README]] |
| `srv-gui` | The iced desktop app, for watching and hosting | [[srv-gui/README]] |
| `srv-host` | CLI working directly on a host's data | [[srv-host/README]] |
| `srv-watch` | Viewer CLI | [[srv-watch/README]] |
| `srv-cli` | What the two CLIs share, such as account commands | [[srv-cli/README]] |

`srv-mobile` is the Android and iOS app. It isn't a crate: it's a TypeScript port of the client side of `srv-core`, and never hosts. See [[srv-mobile/README]].

`srv-react` isn't a crate either: it's React components for showing videos and feeds on any website. It only watches, and never signs in. See [[srv-react/README]].

`srv-cdk` is TypeScript too: AWS CDK constructs that set up everything `srv-aws` needs. See [[srv-cdk/README]].

## Decisions that shape everything

- **Hosts and clients only share a spec.** All a client needs is a feed's URL. Feeds contain every other URL (streams, comments, ratings), and clients use those rather than building them, so other hosts can lay theirs out differently. See [[FeedFormat]].
- **The database is the source of truth.** Feed XML isn't stored: it's rendered on request, so it can't drift from the videos table and always reflects the current `public_url`.
- **An account is a keypair.** There are no passwords or central identity. See [[AccountKeys]].
- **Everything viewer-side is local.** Follows, recommendations and downloads live on the viewer's machine, and hosts aren't told who follows them. See [[Recommendations]].
- **`feed#id` is the only link to a video.** Stream URLs exist for players, and aren't something to share or store: they can change, and can hold an access token. What follows `#` never reaches a server, so a link can't serve bytes itself: clients fetch the feed and look the guid up. See `srv-core/src/feed/reference.rs`.

## Life of a video

```mermaid
sequenceDiagram
  participant C as srv-gui or srv-host
  participant D as srv-daemon
  participant V as Viewer
  C->>D: upload (or srv-host writes directly)
  Note over D: Stored as pending, hidden from feeds
  D->>D: worker converts to the master MP4
  Note over D: Ready, listed in the feed
  V->>D: GET /feeds/slug.xml
  D-->>V: sources: /stream/id and /stream/id/hls
  V->>D: GET /stream/id (Range requests)
  V->>D: GET /stream/id/hls/720/3.ts
  D->>D: encode the segment on first request, then cache it
```

`srv-host` writes to the database without telling the daemon, which is why conversion jobs live in the database and are polled for. See [[Transcoding]] and [[Storage]].

## Where data lives

Directories come from `srv-core/src/dirs.rs`, one set per role. On Linux:

| Role | Config | Data |
|---|---|---|
| Host | `~/.config/srv-host/host.json` | `~/.local/share/srv-host/`, see [[Storage]] |
| Viewer | | `~/.local/share/srv-watch/` (database, [[Downloads\|downloads]]) |
| User | `~/.config/srv/accounts/` | |

## Known gaps

- `srv-host server install` has no Windows version, and the desktop app doesn't bring GStreamer with it.
- ffmpeg decodes untrusted files with time and memory limits, restricted to reading local files, but it isn't sandboxed beyond that unless run in a container, as on AWS and in the Docker image. Memory limits aren't enforced on macOS or Windows.
- The GUI's Settings page doesn't expose `transcode.*`, unlike `srv-host config`.
- See also [[Transcoding#Known limits]].
