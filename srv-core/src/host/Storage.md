# Host storage

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

How a host keeps its data. `Host` is a config plus an open SQLite connection, and it's cheap to open: the daemon opens one per request through `with_host`.

## Data directory

```text
srv.db              the database
jwt_secret          signs bearer and access tokens
daemon.log          the daemon's log
daemon.json         the running daemon's control file, removed on clean exit
videos/<id>.mp4     master copies
videos/.staging/    uploads in progress, and conversion output
thumbnails/<id>.*   uploaded thumbnails
cache/hls/<id>/<rung>/<n>.ts   encoded segments; safe to delete
```

## Schema
Each domain keeps its schema beside its queries: `feed_store.rs`, `video.rs`, `social.rs` and `access.rs`. `MIGRATIONS` in `mod.rs` lists them in order, and `db::migrate` applies whatever is past `PRAGMA user_version`. See the migration rule in [[CONTRIBUTING#Conventions]].

## Upload pipeline
`StagedUpload` in `video.rs` handles uploads from the API and `publish_file`, which `srv-host` calls directly.

1. **Staging.** Bytes go to `videos/.staging/{id}.part`. The first 64 bytes are sniffed for MP4, MOV, WebM or MKV, because extensions lie, and `max_upload_bytes` is enforced as data arrives.
2. **Commit.** With ffmpeg available, the file is probed and unreadable files are refused. It's then renamed into place and recorded.
3. **Cleanup.** `Drop` removes staged and placed files on any failure, so a video is either fully stored or not there at all.

The sniff is also a security boundary: it keeps ffmpeg's playlist-style demuxers (HLS, concat), which can reference other files, away from untrusted input. Think this through before accepting more formats.

Video ids are random (`nanoid`), and paths come from the database rather than request input, so a request can't name an arbitrary file.

## Video status
`VideoStatus` is `Pending → Processing → Ready`, or `Failed`. Only `Ready` videos appear in feeds or stream, while owners see all of them. Status lives in the database because `srv-host` adds videos without the daemon knowing. See [[Transcoding]].

Rows default to `ready`: without ffmpeg a video goes straight there, with no dimensions or duration recorded, and so isn't scalable.

## Rendering feeds
`feed_store::render` builds XML from the database on each request, using the current `public_url`. `posts` in `video.rs` assembles each post's sources, adding `?access=` tokens where needed.

## Configuration
`HostConfig` loads with figment. Lowest to highest priority: defaults, `host.json`, `SRV_*` variables (with `__` for nesting), then a JSON string. Editors such as the GUI must use `load_saved` and `save`, which skip the environment, so overrides never get written into the file. The options are listed for users in [[configuration|Host settings]].
