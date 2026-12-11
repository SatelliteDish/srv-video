# srv-host

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../../for-users/README.md).

The admin CLI for the machine a host runs on. It works on the host's data directly through `srv-core`, rather than the API, so it doesn't need the server running and works over SSH. The exception is `remote`, which manages a host somewhere else over its API, and covers the basics.

| File | Commands |
|---|---|
| `src/admin.rs` | `admin` |
| `src/config.rs` | `config`, using `HostConfig::load_saved` and `save` so environment overrides never reach the file |
| `src/feed.rs` | `feed`, including `feed edit` and `feed access` |
| `src/remote.rs` | `remote`, using `ApiClient` |
| `src/server.rs` | `server`, using `core/src/host/daemon.rs` |
| `src/video.rs` | `video`, including `video edit` |

`account` comes from [README](../cli-common/README.md).

`config` skips the usual config loading in `main`, so a broken setting can still be fixed with it.

The `edit` commands keep their changes in a pure `apply` that takes the current values, so "only what you give changes" can be tested without a database. A repeatable flag replaces the whole list, and a `--no-*` flag clears it.

Because it bypasses the daemon, anything it adds must be discoverable: videos it stores are found by the daemon's [worker](../../core/src/host/Transcoding.md#the-worker) polling the database.

Commands are documented for users in [srv-host commands](../../for-users/hosting/srv-host-commands.md).
