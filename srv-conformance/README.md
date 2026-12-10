# srv-conformance

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Checks that a host speaks the srv API, from outside, over HTTP. It doesn't care what the host is built on, so this suite is what "the same API" means for every backend.

```bash
cargo build -p srv-daemon -p srv-conformance
target/debug/srv-conformance --daemon                   # a new daemon, with temporary data
target/debug/srv-conformance --daemon --no-transcoding  # the same, with transcoding off
target/debug/srv-conformance --host https://videos.example --admin-key admin.pem

# A program with the host inside it, under a path. These are built with --all-targets.
target/debug/srv-conformance --daemon --daemon-bin target/debug/examples/axum_mounted --under /video
```

Add `--signed-media` for a host sending clients to object storage, as that can't do everything a host serving files itself can.

Add `--no-transcoding --large-upload-mib 2048` to also send a video too large to hold in memory, and watch how much memory the host uses while it does. Put `TMPDIR` on a real disk first.

`--daemon` needs ffmpeg to make its test clips, unless you pass `--no-transcoding` or `--clip`. Use `--filter` to run some of the scenarios, and `--jobs` to change how many run at once.

Pointing it at a live host is safe for its viewers but not invisible: it creates feeds named `conformance-*` and removes them afterwards, so a run that's killed partway leaves some behind.

## How it's written

- **Routes and signed messages are spelled out**, not taken from `srv-core`. If the protocol changes by accident, the suite fails instead of quietly changing along with it.
- **Links come from feeds and playlists** wherever clients get them from there, so hosts can lay out their media however they like. Redirects are followed, as clients do.
- **Scenarios don't share anything.** Each makes its own accounts and feeds, so they can run at once, and against a host already in use.
- **A refused upload may not get an answer.** A host can reject a request before reading its body and close the connection, so the client sees an error writing instead of the status. `Req::refused` allows for that, but still fails if it can't connect at all.

## What belongs here

Anything a client could see. Things that can only be seen from inside stay in the tests next to the code, such as which files are left on disk, the state of the worker, and restarting with different settings. See `srv-server/src/api/tests.rs`.
