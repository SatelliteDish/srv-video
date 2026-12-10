# Installing

There are no ready-made downloads yet, so for now you build srv from source. This needs [Rust](https://rustup.rs) and Git, and the desktop app needs GStreamer as well.

```bash
git clone <this repository's address>
cd srv
cargo build --release --workspace
```

The tools end up in `target/release/`: `srv-gui`, `srv-watch`, `srv-host` and `srv-daemon`. Keep `srv-daemon` in the same folder as `srv-gui` and `srv-host`, or on your `PATH`, so they can start it.

## For watching in the desktop app
Install GStreamer with its plugins, which is what plays the video. On Arch Linux:

```bash
sudo pacman -S gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav
```

Other systems have similarly named packages. If videos play but choosing a lower quality fails, a plugin is the most likely thing missing.

## For hosting
Install [ffmpeg](https://ffmpeg.org), which includes `ffprobe`. srv uses it to [[video-conversion|convert uploads and offer lower qualities]]. A host still works without it, but videos are published exactly as uploaded and only at their own resolution.

## Next
- Just watching? Go to [[in-the-app|Watching in the app]].
- Publishing? Go to [[getting-started|Start hosting]].
