# Changelog

## Unreleased: 0.1.0

The first release.

### Run it your way
- Downloadable programs for Linux, macOS and Windows, and a Docker image with ffmpeg included. The command line tools are on npm and crates.io too.
- Built-in HTTPS, with a certificate from Let's Encrypt or your own files.
- `srv-host server install` keeps the server running with systemd or launchd.
- Hosts on AWS from a few lines of TypeScript, with `@srv-video/cdk`: serverless, or always running in containers.
- Postgres and S3-compatible storage, so more than one server can share a host.
- srv can run inside your own Express, Next.js, Axum or Actix app, under any path.
- Any website can show a host's public videos. `@srv-video/react` has a player and a feed viewer for React.

### Publishing and watching
- Feeds, comments, ratings, private feeds and allow lists, with the desktop app, a phone app and command line tools.
- Feeds say when each video was uploaded, which RSS readers show too.
- Uploads carry on after a dropped connection.
- Uploads are converted in the background, with lower qualities available as HLS.
- ffmpeg now has limits on time and memory.

### Known limits
- The AWS option hasn't been deployed to a real AWS account yet.
- The desktop app needs GStreamer installed, and has only been packaged for Linux.
- The phone app hasn't been built for iOS yet.
- `srv-host server install` isn't available on Windows.
