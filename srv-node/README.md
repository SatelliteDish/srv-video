# @srv-video/node

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Mounts a srv video host inside a Node app. It's [[srv-server/README|`srv-server`]] running in your process as a native addon, rather than a separate server to run and proxy to.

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
// app/video/[...path]/route.js
import { sharedSrv } from '@srv-video/node';

export const dynamic = 'force-dynamic';
export const { GET, HEAD, POST, PUT, DELETE } = sharedSrv({
  publicUrl: process.env.SRV_PUBLIC_URL, // such as https://example.com/video
  dataDir: process.env.SRV_DATA_DIR,
  s3: { bucket: process.env.SRV_BUCKET, region: process.env.AWS_REGION },
}).next();
```

```js
// next.config.js
module.exports = { serverExternalPackages: ['@srv-video/node'] };
```

**Keep video in S3, or something that speaks like it.** Next.js removes `Content-Length` from streamed responses, whatever its settings, so players don't get told a video's size if it's served through Next.js. With `s3`, viewers are sent straight to the bucket instead.

### Serverless platforms, such as Vercel
There's no disk that lasts and nothing running between requests, so these need `databaseUrl`, `s3` and `secret`, and `worker: false`. Then nothing's converting uploads, so either:

- set `transcoding: false`, and videos are published as they're uploaded, at one resolution, or
- set `convertElsewhere: true`, and run `srv-daemon` somewhere with ffmpeg, using the same database and bucket. It'll pick up what's waiting.

`dataDir` can be somewhere temporary, such as `/tmp/srv`. Uploads go straight to the bucket, so they aren't limited by the platform's request size.

## How it works
`index.js` builds JavaScript's streams on a small pull API in `src/lib.rs`, rather than using what napi-rs provides, which loses cancellation during a pending read: see [[NodeBridgeSpike]]. Nothing is read from a response until JavaScript asks, which is what keeps a slow viewer from filling memory, and uploads go through a small bounded queue. A viewer going away stops whatever their request started.

## Developing

```bash
npm install
npm run build:debug
../target/debug/srv-conformance --daemon --daemon-bin examples/express.js --under /video
```

`examples/next` is the same for Next.js, in CI with video in S3.
