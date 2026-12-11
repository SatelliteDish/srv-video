# srv-core

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../for-users/README.md).

[The srv format](../spec/README.md) in Rust, and the logic shared by every srv program. A Rust project can use it to read feeds or talk to hosts. It follows the spec and doesn't define it, so anything a host and client must agree on changes there first.

## Modules

| Module | Feature | What it is |
|---|---|---|
| `feed` | always | Reads and writes [feeds](../spec/Feeds.md), with no I/O. See [FeedFormat](src/feed/FeedFormat.md) |
| `protocol` | always | Public routes and constants. Changing a value is a protocol change |
| `account` | always | Keypairs and profiles. See [AccountKeys](src/account/AccountKeys.md) |
| `dirs`, `db`, `error` | always | Paths and atomic writes, SQLite and migrations, errors |
| `host` | `host` | A host's store, videos, access rules and conversion. See [Storage](src/host/Storage.md), [Transcoding](src/host/Transcoding.md), [AccessControl](src/host/AccessControl.md) |
| `api` | `host` (client calls need `client`) | The HTTP API's routes, types and `ApiClient`. See [Api](src/api/Api.md) |
| `watch` | `watch` | Viewer-side follows, fetching, [Recommendations](src/watch/Recommendations.md) and [Downloads](src/watch/Downloads.md). `load_feed` (with `client`) loads a feed signed in, for members-only feeds |
| `transfer` | `transfer` | Passing settings between someone's own devices. Not part of the spec. See [Transfer](src/transfer/Transfer.md) |

## Features
Each binary enables only what it needs: `srv-daemon` and `srv-host` use `host`, and `srv-gui` and `srv-watch` use `client`, `watch` and `transfer`. `client` implies `host`, since it shares the API's types.

## Build script
`build.rs` hashes the source of this crate, `srv-server` and `srv-daemon` into `SRV_BUILD_ID`. The daemon reports it from its health check, so the GUI can notice a local server built from older code.
