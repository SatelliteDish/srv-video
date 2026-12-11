# srv-watch

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../../for-users/README.md).

The viewer CLI. It's built to be script-capable, so failures use exit codes and nothing prompts except `transfer`, which doesn't with `--yes`. Lists are plain aligned text (`output::table`), with links in the last column.

It's a thin layer over `srv_core`, sharing its followed feeds, downloads and accounts with the GUI.

| File | Commands |
|---|---|
| `src/remote.rs` | No commands: signing in, and resolving a link to its feed and post |
| `src/follow.rs` | `follow` (a video link follows its feed, using `feed_url_of`) |
| `src/following.rs` | `following`, including listing and playing by index |
| `src/play.rs` | `play`, and building the address for a quality |
| `src/video.rs` | `qualities`, `info`, `rate`, `comments` |
| `src/downloads.rs` | `downloads`, see [Downloads](../../core/src/watch/Downloads.md) |
| `src/discover.rs` | `home`, `next`, `explore`, see [Recommendations](../../core/src/watch/Recommendations.md) |
| `src/transfer.rs` | `transfer`, see [Transfer](../../core/src/transfer/Transfer.md) |

`account` comes from [README](../cli-common/README.md).

## Things to keep in mind
- **All feed loading goes through `remote::load`,** so members-only feeds work everywhere. It uses `load_feed` with the active account, and watching never creates an account.
- **Teasers load for anyone,** so anything that plays must call `ensure_watchable`, or it would hand a player a URL with no access token.
- **Views:** `play` counts one, as the GUI does, ignoring failures. `--print-url` doesn't, so scripts resolving a URL don't inflate counts.
- **`play` opens `src_set.first()` by default,** which [the format guarantees](../../spec/Feeds.md#sources) is the full video, through the OS's default opener. Lower qualities are HLS, so they depend on what that player supports.

Commands are documented for users in [Watching from the command line](../../for-users/watching/on-the-command-line.md).
