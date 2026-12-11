# @srv-video/cli

Command line tools for [srv](https://github.com/SatelliteDish/srv-video), an open format for publishing and following video.

```bash
npm install --global @srv-video/cli
```

- **`srv-host`** creates and manages your feeds, and runs the server. [Start hosting](../../for-users/hosting/getting-started.md).
- **`srv-watch`** follows feeds and watches videos. [Watching from the command line](../../for-users/watching/on-the-command-line.md).
- **`srv-daemon`** is the server. `srv-host` starts it for you.

Hosts should also install [ffmpeg](https://ffmpeg.org), which converts videos and makes lower qualities.

There are programs for Linux and macOS on x64 and ARM, and for Windows on x64. They're the same ones as in [srv's releases](https://github.com/SatelliteDish/srv-video/releases). To keep a server running with `srv-host server install`, get them from there instead, as updating this package can move them.

## How it works

For people working on srv. The programs are Rust, in [apps/](../../apps), and nothing's compiled or downloaded when this is installed. Each kind of computer has a package of its own with the programs in it, such as `@srv-video/cli-linux-x64`. They're optional dependencies of this one, so npm installs only what fits, and `run.js` finds and runs it.

Those packages aren't in the repo. `packaging/npm.mjs` makes them from a release's downloads, and adds them to this one's `package.json`. To try this with programs you've built:

```bash
cargo build -p srv-host -p srv-daemon -p srv-watch
SRV_CLI_PROGRAMS=$PWD/target/debug node packages/cli/bin/srv-host.js --version
```
