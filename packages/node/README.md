# @srv-video/node

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Mounts a srv video host inside a Node app. It's [[server/README|`srv-server`]] running in your process as a native addon, rather than a separate server to run and proxy to.

## Express

```js
const { createSrv } = require('@srv-video/node');

const srv = createSrv({
  publicUrl: 'https://example.com/video',
  dataDir: '/var/lib/srv',
  admins: ['<your account fingerprint>'],
});

// Before any body parser, as uploads have to reach it untouched.
app.use('/video', srv.express());

process.on('SIGTERM', () => { srv.close(); server.close(); });
```

`publicUrl` has to say where the host really is, including the path, as that's what feeds link to and what logins are checked against.

**Call `srv.close()` when shutting down.** Node can't exit while a request is waiting on the addon.

## Next.js

```js
// lib/srv.js
import { sharedSrv } from '@srv-video/node';

// A function, as building the site loads this file too, without any of these settings.
export const srv = () =>
  sharedSrv({
    publicUrl: process.env.SRV_PUBLIC_URL, // such as https://example.com/video
    dataDir: process.env.SRV_DATA_DIR,
    admins: ['<your account fingerprint>'],
    s3: { bucket: process.env.SRV_BUCKET, region: process.env.AWS_REGION },
  });
```

```js
// app/video/[...path]/route.js
import { srv } from '../../../lib/srv';

export const dynamic = 'force-dynamic';

const handle = (request) => srv().fetch(request);
export { handle as GET, handle as HEAD, handle as POST, handle as PUT, handle as DELETE, handle as OPTIONS };
```

```js
// next.config.js
module.exports = { serverExternalPackages: ['@srv-video/node'] };
```

**Keep video in S3, or something that speaks like it.** Next.js removes `Content-Length` from streamed responses, whatever its settings, so players don't get told a video's size if it's served through Next.js. With `s3`, viewers are sent straight to the bucket instead. Without it, Chrome still plays and seeks, which is enough for trying things out, and Next.js logs a `ResponseAborted` whenever a viewer skips ahead.

Pages can ask the host for things without going over the network, as `srv().fetch(new Request(url))`.

### Serverless platforms, such as Vercel
There's no disk that lasts and nothing running between requests, so these need `databaseUrl`, `s3` and `secret`, and `worker: false`. Then nothing's converting uploads, so either:

- set `transcoding: false`, and videos are published as they're uploaded, at one resolution, or
- set `convertElsewhere: true`, and run `srv-daemon` somewhere with ffmpeg, using the same database and bucket. It'll pick up what's waiting.

`dataDir` can be somewhere temporary, such as `/tmp/srv`. Uploads go straight to the bucket, so they aren't limited by the platform's request size.

## Examples
Each is a site to start from. Set up this folder with `npm install && npm run build:debug`, and build `srv-host` with `cargo build -p srv-host`, then from here:

```bash
../../examples/seed.sh              # something to watch
node examples/express/server.js     # http://127.0.0.1:3000
```

`examples/express` is an ordinary site with an API of its own, and a page showing the feed with no framework. `examples/next` is a creator's site, with its pages made from [[packages/react/README|`srv-react`]]:

```bash
cd examples/next
npm run setup                       # instead of npm install: it builds srv-react too
../../../../examples/seed.sh
npm run dev                         # http://127.0.0.1:3000
```

Run `npm run setup` again after changing `srv-react`, or rebuilding the addon, as npm doesn't notice by itself.

To manage either from a srv app, or with `srv-host remote`, start it with your account as an admin: `SRV_ADMINS='["<fingerprint>"]'`.

## How it works
`index.js` builds JavaScript's streams on a small pull API in `src/lib.rs`, rather than using what napi-rs provides, which loses cancellation during a pending read: see [[NodeBridgeSpike]]. Nothing is read from a response until JavaScript asks, which is what keeps a slow viewer from filling memory, and uploads go through a small bounded queue. A viewer going away stops whatever their request started.

## Developing

```bash
npm install
npm run build:debug
../../target/debug/srv-conformance --daemon --daemon-bin examples/express/server.js --under /video
```

`examples/next/start.sh` is the same for Next.js, in CI with video in S3. Without S3, only the check for a video's length fails.
