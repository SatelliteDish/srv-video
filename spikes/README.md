# Release spikes

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Experiments run before building the serverless and embedded versions of srv, because their results could change the design. Details and sources are in [[AwsSpike]] and [[NodeBridgeSpike]]. They describe what was true on 2026-12-10, so recheck AWS limits and prices before relying on them.

## Redirecting video to signed URLs

Measured with a stand-in: one origin checks access and sends a 302, and a second, on another port, serves byte ranges and refuses unsigned requests. HLS media playlists list absolute signed URLs.

| Client | Redirect | Seeking | HLS |
|---|---|---|---|
| GStreamer `playbin` (the desktop app's engine) | Works | Works | Works |
| ExoPlayer (the Android app's release build, on an emulator) | Works | Works | Works |
| mpv, ffmpeg | Works | Works | Works |
| VLC | Works | Same as without the redirect | Not tested |
| reqwest, Node `fetch` | Works | Range requests work | Doesn't apply |
| `expo/fetch` on Android (fetching a thumbnail) | Works | Doesn't apply | Doesn't apply |
| AVPlayer (iOS), `expo/fetch` on iOS | **Not tested** | | |

- `Authorization` isn't forwarded across origins by reqwest or Node `fetch`, so tokens don't reach the CDN.
- mpv, ffmpeg and ExoPlayer go back to the first URL on each seek of the direct video, so a seek costs one Lambda call, and a cold start delays it. GStreamer doesn't.
- This used plain HTTP on loopback, not real CloudFront.

## Aurora DSQL

It still fits, but needs more care than SQLite:

- **A transaction is limited to 3,000 rows and 10 MiB**, cascades included. Large access lists have to load in batches and switch over by flipping one row, and deleting a big feed has to happen in batches in the background.
- **Migrations need their own runner:** one DDL statement per transaction, no DML with it, `CREATE INDEX ASYNC`, and no defaults or constraints on `ADD COLUMN`. The version goes in a table.
- **`srv-core/src/host/access.rs:190`** uses `ON CONFLICT` without a target, which Postgres rejects.
- **The driver AWS supports from Rust is SQLx.** No verified `tokio-postgres` example turned up.

Not confirmed, and needing a real cluster: `ON CONFLICT ... DO UPDATE ... WHERE`, the job-claiming `UPDATE`'s exact form, how long an idle cluster takes to wake, and real DPU per request.

## Cost

Estimated monthly totals for us-east-1, assuming encoding at 60 fps (veryfast) and 20 fps (medium). Those speeds are estimates, and the Fargate share scales directly with them.

| Creator | Library | Viewer traffic | veryfast | medium |
|---|---|---|---|---|
| Small: 10 videos a month | 100 GB | 500 GB | $3.83 | $6.03 |
| Tiny: 2 videos a month | 10 GB | 20 GB | $0.52 | $0.96 |

Storage and conversion drive the cost, not bandwidth, until traffic passes CloudFront's free 1 TB. Storage keeps growing with the library. Moving to R2 would save under $1 at these sizes, and lose wildcard signed URLs and the single domain.

## Node addon

Viable using the pull bridge in `spikes/node-bridge/`, and not napi-rs's built-in `ReadableStream` conversion, which loses cancellation during a pending read.

Measured on Linux x64 with generated data, on the final build: 10 and 100 GiB moved exactly in both directions, peak memory was about 200 MiB uploading and 350 MiB downloading whatever the volume, a stalled reader stopped the producer, and cancelling took milliseconds. arm64, macOS, Windows, browsers, and handlers doing real I/O weren't tested.

What this means for the package:

- **Hosts must call `srv.close()` at shutdown**, because a pending read keeps Node from exiting.
- **Next.js strips `Content-Length` from streamed responses**, even with `compress: false`, and with no addon involved. Range requests still work, but plain 200s have no size. Mounted in Next.js, video should redirect to object storage, which keeps its real headers.
- **Build each binary on its own libc and load-test it.** A musl target built on a glibc host gave a binary that links glibc and won't load on Alpine.

## Uploading from a phone

Tested on an Android emulator with a release build, on a 192 MB Java heap limit. Sending parts with `expo/fetch` ran out of heap and crashed the app: its buffers piled up when parts had to be retried. Parts now go through a small file on disk and Expo's uploader, which streams from there.

- A 1 GB video in 61 parts took about 90 seconds, with the Java heap staying under 100 MB, however long it ran.
- Killing the host partway, letting the retries run out, restarting it and choosing **Carry on uploading** sent only the missing parts. The stored video's stream hash matched the source.
- `File.write` is asynchronous, so anything that uses a file right after writing it has to await it.
- iOS hasn't been tried, and none of this ran on a physical device.
