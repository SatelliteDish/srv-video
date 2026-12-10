# srv-daemon

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

The Actix Web server: it serves feeds and video, the [[Api|HTTP API]], and runs conversions. It's kept minimal so it can sit behind an existing server as a reverse proxy target.

## Layout

| File | What it does |
|---|---|
| `src/main.rs` | `AppState`, `with_host`, public routes, startup |
| `src/stream.rs` | Files with Range support, on-demand HLS, `SegmentEncoder` |
| `src/worker.rs` | Background conversion and cache trimming, see [[Transcoding]] |
| `src/api/` | API handlers, mirroring `srv-core/src/api/` |
| `src/error.rs` | Turns core errors into JSON responses |

## Public routes
Defined in `srv-core/src/protocol.rs`:

| Route | What it serves | Access action |
|---|---|---|
| `/feeds/{slug}.xml` | The feed, rendered per viewer | `See` |
| `/stream/{id}` | The master, with Range support | `Watch` |
| `/stream/{id}/hls` | HLS playlists; `?d=WxH` for one resolution | `Watch` |
| `/stream/{id}/hls/{height}/{segment}.ts` | One segment, encoded on demand | `Watch` |
| `/thumbnail/{id}` | Video thumbnail | `See` |
| `/feeds/{slug}/image` | Feed picture | `See` |

Files also answer `HEAD`. Range handling supports 206, 416, `ETag`, `Last-Modified`, `If-None-Match` and `If-Range`. Multi-range requests fall back to the whole file.

## Patterns
- **`with_host(&state, |host| …)`** opens a `Host` on actix's blocking pool, because rusqlite is synchronous. Use it for all database work in handlers. Keep the closure free of awaits.
- **`Viewer`** is an extractor for who's asking, by bearer token or `?access=` token. See [[AccessControl]].
- **Startup** writes a `ControlFile` once listening, which is how local clients find the daemon, and removes it on clean exit. See `srv-core/src/host/daemon.rs`.

## Tests
`src/api/tests.rs` runs real requests against a real app. See [[CONTRIBUTING#Testing]].
