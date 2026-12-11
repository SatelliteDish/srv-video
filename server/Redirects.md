# Sending players elsewhere

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Hosts can redirect players to object storage or a CDN, as [[spec/Feeds#Video|the spec]] allows. Before relying on that, these were tried on 2026-12-10.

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
