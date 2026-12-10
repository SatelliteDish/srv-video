# Transcoding

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Spread over `srv-core/src/host/transcode.rs` (what to run), `srv-server/src/worker.rs` (conversions) and `srv-server/src/stream.rs` (segments). ffmpeg is an optional dependency, run as a subprocess.

## The master
Every upload becomes one master: H.264 (`yuv420p`) and AAC in an MP4 with `+faststart`, which `/stream/{id}` serves. This format was chosen because it plays nearly everywhere. `plan_master` picks `Remux` when codecs and container already fit, and `Encode` otherwise. Metadata and chapters are dropped either way, since phone videos can include where they were filmed. Rotation isn't metadata, so it survives.

## The worker
One job at a time, for as long as the daemon runs.

```mermaid
flowchart LR
  P[Poll every 5s] --> A{Enabled, pending job, ffmpeg found?}
  A -- no --> P
  A -- yes --> C[claim_next_job]
  C --> F[Probe, run ffmpeg, probe result]
  F --> R[finish_job: Ready]
  F --> X[fail_job: Failed]
```

- **Jobs live in the database**, because `srv-host` adds videos without the daemon knowing, and so unfinished work survives a restart. Any number of processes can claim from it. A claim is a lease that's renewed while converting, so if a converter stops, another takes over its video within two minutes, including the same one after restarting.
- **Missing ffmpeg isn't a failure of the video.** Availability is re-checked while jobs wait, and they stay pending, so a temporarily missing binary can't mark everything failed.
- **`finish_job` handles deletion races:** if the video was removed during conversion, the output is discarded.
- **Startup order matters.** The reset runs to completion before cache trimming starts, because opening a host can migrate its database, and two connections can't do that at once.
- **Cache trimming is its own task,** as a conversion can take hours, and it runs even with transcoding off.

## On-demand HLS
Other resolutions aren't stored. A playlist is written from the master's duration, and each segment is encoded the first time someone asks for it.

- **Ladder:** 480, 720 and 1080 (`LADDER`), measured on the short side so portrait video works the same way. Never scaled up.
- **Segments:** 6 seconds (`SEGMENT_MS`). A remainder under 500 ms joins the last segment rather than becoming its own.
- **Timestamps:** every segment gets `-output_ts_offset`, plus 1 second, because encoders shift the first frames forward when they'd land before zero, which would misalign segment 0.
- **Access:** the feed's rules are re-checked on the playlist and on every segment.
- **Tokens:** written into playlists, because players send no headers. `safe_token` drops anything that isn't plain, so a query string can't inject playlist lines.

### `SegmentEncoder`
Anyone can request segments on a public feed, so this bounds the cost:

- `max_concurrent_segments` caps encodes. A request waits up to 30 seconds for a slot and then gets 503 with `Retry-After`.
- Requests for the same segment share one encode, through per-segment locks.
- Output goes to `.ts.part` and is renamed, so a cached segment is always complete.
- Dropping the future, as happens when a viewer leaves, kills ffmpeg (`kill_on_drop`) and removes the partial file.

## Safety
Uploads are untrusted, so every invocation uses `-protocol_whitelist file`, enforced by the test `every_command_only_reads_local_files`. Upload formats are also limited, see [[Storage#Upload pipeline]].

## Known limits
- **No limits on ffmpeg itself:** no timeout, memory cap or sandbox. A time limit is awkward because long uploads can legitimately take hours.
- **HDR:** no tone mapping, so HDR sources come out washed out.
- **Unconverted videos stay that way:** there's no backfill for videos published without ffmpeg.
- **Multi-resolution playlist in GStreamer:** with a cold cache and an unsynced sink, `playbin` stalled right after a resolution switch, even though the server had served every segment. Real-time playback finished in the one run tried, and the single-resolution `?d=` playlist never stalled, so the player's picker uses `?d=` and doesn't offer "Auto". Segments are encoded separately, so MPEG-TS continuity counters restart in each, which is a suspected but unproven contributor.
