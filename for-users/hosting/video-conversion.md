# Video conversion and quality

You don't need to know anything about video formats. Upload your file and srv prepares it.

## What happens to an upload
1. **It's checked.** You can upload MP4, MOV, WebM and MKV files, up to 10 GiB by default. Damaged files are refused.
2. **It's converted in the background,** one video at a time, into an MP4 that plays nearly everywhere. Files that already suit are only rewrapped, which is quick and doesn't reduce quality.
3. **It's published.** The video stays hidden from viewers until this is finished. If the server restarts partway, it starts that video again.

> [!IMPORTANT]
> The converted copy **replaces** your upload, and details embedded in the file, such as where it was filmed, are removed. Keep your own original if you might want it later.

## Lower qualities
Viewers can choose 1080p, 720p or 480p, but only resolutions below the video's own. Videos smaller than 480p just have the original. These aren't stored ahead of time: each short piece is made the first time someone asks for it, then kept for the next viewer.

So you store one copy of each video plus a cache of what's actually being watched. The cache is limited to 20 GiB by default, with the oldest pieces deleted first, and it can always be remade. On a slow machine a viewer may wait a moment the first time, and when too many pieces are being made at once, viewers are asked to retry shortly.

## If conversion fails
The video stays hidden, and **Videos** or `srv-host video list` shows why. Delete it and try again, perhaps with a different export of the file.

## Without ffmpeg
If ffmpeg isn't installed, or conversion is [[configuration|turned off]], new videos are published exactly as uploaded with no other qualities. Some viewers may not be able to play them.

Videos already waiting to convert stay hidden until ffmpeg is available again.

## Known limits
- **HDR footage,** common from recent phones, will look washed out after conversion. Export it as standard dynamic range first.
- **Videos published without conversion aren't converted later,** so they don't gain lower qualities if you install ffmpeg afterwards.
