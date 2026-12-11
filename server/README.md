# srv-server

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../for-users/README.md).

A host that follows every layer of [the srv format](../spec/README.md), as a library: feeds and video, the [HTTP API](../core/src/api/Api.md), and conversions. `Engine` gives an Axum `Router`, which is a standard Tower service, so the one server can run by itself as [`srv-daemon`](../apps/daemon/README.md), or inside something else.

```rust
let engine = Engine::new(HostConfig::new("https://example.com/video", "/var/lib/srv"))?;
engine.spawn_worker();
let app = Router::new().nest("/video", engine.router());
```

`public_url` has to say where the host really is, including the path it's mounted under, as that's what feeds link to and what logins are checked against.

`examples/axum_mounted.rs` is a whole site: anyone can look through its videos, and people who join can watch them.

```bash
cargo build -p srv-host && examples/seed.sh teaser    # something to watch
cargo run -p srv-server --example axum_mounted        # http://127.0.0.1:3000
```

To show videos on the site's own pages with React, see [`@srv-video/react`](../packages/react/README.md).

## Layout

| File | What it does |
|---|---|
| `src/lib.rs` | `Engine`, `with_host`, public routes |
| `src/stream.rs` | Files with Range support, on-demand HLS, `SegmentEncoder` |
| `src/cors.rs` | Lets other websites read what viewers can, see [Other websites](../spec/Feeds.md#other-websites) |
| `src/worker.rs` | Background conversion and cleanup, see [Transcoding](../core/src/host/Transcoding.md) |
| `src/api/` | API handlers, mirroring `core/src/api/` |
| `src/error.rs` | Turns core errors into JSON responses, and `JsonBody` |

## Public routes
Defined in `core/src/protocol.rs`. Only the feed's is part of the spec: clients get the others from the feed.

| Route | What it serves | Access action |
|---|---|---|
| `/feeds/{slug}.xml` | The feed, rendered per viewer | `See` |
| `/stream/{id}` | The master, with Range support; `?download=1` to save it | `Watch` |
| `/stream/{id}/hls` | HLS playlists; `?d=WxH` for one resolution | `Watch` |
| `/stream/{id}/hls/{height}/{segment}.ts` | One segment, encoded on demand | `Watch` |
| `/thumbnail/{id}` | Video thumbnail | `See` |
| `/feeds/{slug}/image` | Feed picture | `See` |

Files also answer `HEAD`. Range handling supports 206, 416, `ETag`, `Last-Modified`, `If-None-Match` and `If-Range`. Multi-range requests fall back to the whole file.

Axum can't have anything else in a path segment with a parameter, so handlers check for `.xml` and `.ts` themselves.

## Patterns
- **`with_host(&state, |host| …)`** opens a `Host` on the blocking pool, because rusqlite is synchronous. Use it for all database work in handlers.
- **`Viewer`** is an extractor for who's asking, by bearer token or `?access=` token. See [AccessControl](../core/src/host/AccessControl.md).
- **`JsonBody`** is for JSON request bodies, as Axum's own extractor rejects them with its own status codes and plain text.

## Tests
`src/api/tests.rs` runs real requests against a real router. See [Testing](../CONTRIBUTING.md#testing). They only cover what can't be checked from outside: [`srv-conformance`](../conformance/README.md) is what says a host does the right thing.
