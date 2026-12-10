# The player

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

`player.rs` owns the video and its controls, and `video_page.rs` puts it on a page with details and comments.

## Who owns what
`Player` holds playback state. `WatchMode` holds what outlives a video:

- `audio`: copied back after every player message, so volume carries to the next video. Kept for the session only.
- `fullscreen`: changes the whole window, so `main.rs` asks `is_fullscreen` and swaps the layout. The upload-cancel warning stays visible even in fullscreen.
- downloads: see [[Downloads]].

## Switching quality
`Video::new` blocks for up to 5 seconds waiting for GStreamer, and a scaled version may need encoding first, so it can't run on the UI thread.

1. `PickQuality` opens the new video with `ui::blocking`, then immediately mutes and pauses it. The old video keeps playing.
2. `QualityOpened` carries the video in `Opened`, an `Arc<Mutex<Option<Video>>>`, because messages must be `Clone` and `Video` isn't.
3. If the quality is still the one wanted, `switch_to` applies the audio settings, seeks to the current position and takes over, keeping the paused state.

Comparing against `switching` also protects against going to another video mid-switch: the URL won't match, so the late arrival is dropped.

Known rough edges:

- The new stream plays from 0 for a moment before it's muted, so a brief audio blip is possible.
- Opening at 0 encodes the first two segments of a rendition once, wastefully, before seeking.
- Failure after 5 seconds is reported, and leaves the old quality playing. Disconnecting also cancels that encode on the server, so a retry on a very slow host starts over.

## Quality options
`qualities` in `srv-core/src/feed/source.rs`, shared with `srv-watch`, combines the master with the sizes from the multivariant playlist, which `fetch_resolutions` parses. The host's playlist is the source of truth, so the client assumes no ladder. Sizes at or above the master are left out, since a scaled copy of the same size only looks worse. A failed fetch stays quiet, as the original is still watchable.

"Auto" isn't offered, see [[Transcoding#Known limits]].

## Untrusted input
`Player::new` only accepts web URLs, as sources come from feeds. Local playback goes through `Player::local`, see [[Downloads#Playback]].

Volume is linear, as GStreamer's `volume` property is. A perceptual curve would feel better at the low end.
