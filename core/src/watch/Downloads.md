# Downloads

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

`downloads.rs` saves videos for offline viewing: a file in `<watch data dir>/downloads/`, plus a row in the viewer database. The GUI side is `apps/gui/src/watch/downloads.rs`, and `apps/watch/src/downloads.rs` is the CLI's. Both share the same folder and rows.

- **Ids** are a blake3 hash of the feed URL and guid. Without a guid it uses the source URL minus its query, as access tokens change.
- **File names never come from the feed.** The name is the id plus an extension from a short allowlist (`extension`), so a hostile MIME type can't escape the folder.
- **What's saved is the master,** the first non-dynamic source. Scaled versions are many pieces, and only exist on demand.
- **Writes go to `<id>.part`** and are renamed when complete, after checking the size against `Content-Length`. `PartFile` removes the file on drop, so cancelling is just dropping the future. `clear_unfinished` cleans up after the app closes mid-download. Only the GUI calls it, at startup: it would delete a download another process is running, so the CLI handles Ctrl-C itself by dropping the future.
- **Responses must look like video** (`video/*` or `application/octet-stream`), which stops an error page being saved as a video.
- **The HTTP client has no overall timeout,** since a video can take hours, unlike the feed client. It only limits connecting and silence between reads.

Thumbnails are best-effort: failing to fetch one doesn't fail a finished download.

## Playback
A downloaded video opens through `video_page::State::downloaded`, with no social URLs or recommendations, as these need the host. It's the only route to `Player::local`: `Player::new` refuses non-web URLs, so a feed can't make the player open a local file.
