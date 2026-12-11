# Installing

There are a few ways to get srv, and they're all the same programs. **Not sure?** Download them.

| | What you get | You need |
|---|---|---|
| [A download](#downloads) | The command line tools, and the desktop app on Linux | Nothing |
| [[docker\|Docker]] | A host, with ffmpeg | Docker |
| [npm](#with-npm) | The command line tools | [Node.js](https://nodejs.org) |
| [cargo](#with-cargo) | The command line tools | [Rust](https://rustup.rs) and a C compiler |

## Downloads
Download the file for your system from the [releases page](https://github.com/SatelliteDish/srv-video/releases), and unpack it somewhere on your `PATH`. Keep `srv-daemon` in the same folder as `srv-host`.

| File | For |
|---|---|
| `srv-…-x86_64-unknown-linux-musl.tar.gz` | Linux on most PCs and servers |
| `srv-…-aarch64-unknown-linux-musl.tar.gz` | Linux on ARM, such as a Raspberry Pi 4 or newer |
| `srv-…-aarch64-apple-darwin.tar.gz` | Macs with Apple silicon |
| `srv-…-x86_64-apple-darwin.tar.gz` | Macs with Intel |
| `srv-…-x86_64-pc-windows-msvc.zip` | Windows |
| `srv-desktop-…-x86_64-unknown-linux-gnu.tar.gz` | The desktop app, with the server for hosting from it. Linux only for now |

Hosting on a server? [[docker|Docker]] has everything in one image, and [[choosing-a-setup|Choosing a setup]] compares the options.

## With npm

```bash
npm install --global @srv-video/cli
```

This downloads `srv-host`, `srv-watch` and `srv-daemon`, ready to use. To [[running-as-a-service|keep a server running]], get them from the downloads instead, as npm can move them when it updates.

## With cargo

```bash
cargo install srv-host srv-daemon srv-watch
```

This compiles them, which takes a few minutes. With [cargo-binstall](https://github.com/cargo-bins/cargo-binstall), `cargo binstall` and the same names downloads them instead.

`srv-host` needs `srv-daemon` to run a server, so install both. If you only want to watch, `srv-watch` is enough.

> [!NOTE]
> Installing with npm or cargo works once srv's first release is out.

## Building from source
The desktop app on macOS and Windows, and the very latest changes, need building from source. This needs [Rust](https://rustup.rs) and Git, and GStreamer's development files for the app:

```bash
git clone https://github.com/SatelliteDish/srv-video
cd srv-video
cargo build --release --workspace
```

The tools end up in `target/release/`.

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
