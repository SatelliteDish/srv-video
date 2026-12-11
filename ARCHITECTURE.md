# Architecture

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

srv is a format first: [[spec/README|the spec]] says what hosts and clients have to do to work together, whatever they're built with. Everything else in this repository is one implementation of it, and this page is how that fits together.

New here? Read [[spec/README|the spec's overview]], then this, then [[CONTRIBUTING]].

## The folders

| Folder | What's in it |
|---|---|
| `spec/` | The format, for anyone implementing it in any language. It doesn't mention the code here |
| `conformance/` | Checks that any host follows the spec, from outside |
| `core/`, `server/` | What everything else is built on: the spec in Rust and shared logic, and the host as a library |
| `apps/` | Programs people run. `cli-common` isn't one: it's what `srv-host` and `srv-watch` share |
| `packages/` | What goes in other people's projects, published to npm or crates.io. What only one of them uses is inside it, such as the programs in `packages/cdk/programs` |
| `examples/` | What's needed to try the examples, which are beside what they're examples of |
| `for-users/` | The user guide |
| `website/` | [srv-video.org](https://srv-video.org): the user guide and the spec as a site, and the [[Transfer\|transfer server]]. See [[website/README]] |
| `packaging/` | Docker, and the scripts that make a release. See [[RELEASING]] |

Folders don't have `srv-` in their names, and crates, programs and packages do.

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
  react["@srv-video/react"] -- feeds and video --> daemon
```

| Crate | Role | Docs |
|---|---|---|
| `srv-core` | The spec in Rust, and all shared logic: feed format, routes, host store, viewer logic | [[core/README]] |
| `srv-server` | The server as a library: public feeds and video, plus the API | [[server/README]] |
| `srv-daemon` | That server as a program of its own | [[apps/daemon/README]] |
| `srv-actix` | Mounts that server inside an Actix Web app | [[packages/actix/README]] |
| `srv-node` | Mounts that server inside a Node app, for Express and Next.js | [[packages/node/README]] |
| `srv-aws`, `srv-convert` | That server on AWS, in Lambda or a container, and conversions as a task of their own | [[packages/cdk/README]] |
| `srv-conformance` | Checks that any host follows the spec, from outside | [[conformance/README]] |
| `srv-gui` | The iced desktop app, for watching and hosting | [[apps/gui/README]] |
| `srv-host` | CLI working directly on a host's data | [[apps/host/README]] |
| `srv-watch` | Viewer CLI | [[apps/watch/README]] |
| `srv-cli` | What the two CLIs share, such as account commands | [[apps/cli-common/README]] |

`srv-mobile` is the Android and iOS app. It isn't a crate: it's a TypeScript port of the client side of `srv-core`, and never hosts. See [[apps/mobile/README]].

`@srv-video/react` isn't a crate either: it's React components for showing videos and feeds on any website. It only watches, and never signs in. See [[packages/react/README]].

`@srv-video/cdk` is TypeScript too: AWS CDK constructs that set up everything `srv-aws` needs. See [[packages/cdk/README]].

## Decisions that shape everything

- **Hosts and clients only share a spec.** Nothing here gets to rely on being talked to by something else from here. All a client needs is a feed's URL. Feeds contain the others (streams, comments, ratings), and clients use those rather than building them. See [[spec/Feeds|Feeds]].
- **Only the feed is required.** Accounts, comments and management are layers a host can leave out, so clients can't assume any of them. See [[spec/README#Layers|Layers]].
- **The database is the source of truth.** Feed XML isn't stored: it's rendered on request, so it can't drift from the videos table and always reflects the current `public_url`.
- **An account is a keypair.** There are no passwords or central identity. See [[spec/AccountsAndAccess|Accounts]].
- **Everything viewer-side is local.** Follows, recommendations and downloads live on the viewer's machine, and hosts aren't told who follows them. See [[Recommendations]].
- **`feed#id` is the only link to a video.** Stream URLs exist for players, and aren't something to share or store: they can change, and can hold an access token. What follows `#` never reaches a server, so a link can't serve bytes itself: clients fetch the feed and look the guid up. See `core/src/feed/reference.rs`.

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

Directories come from `core/src/dirs.rs`, one set per role. On Linux:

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
