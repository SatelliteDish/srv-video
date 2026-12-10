// A Next.js app with srv mounted at /video. Takes its settings from the environment, so the
// conformance suite can test it: see `srv-conformance --daemon-bin`.
import { sharedSrv } from '@srv-video/node';

export const dynamic = 'force-dynamic';

const handlers = () =>
  sharedSrv({
    publicUrl: process.env.SRV_PUBLIC_URL,
    dataDir: process.env.SRV_DATA_DIR,
    admins: JSON.parse(process.env.SRV_ADMINS),
    transcoding: process.env.SRV_TRANSCODE__ENABLED === 'true',
    // Next.js strips Content-Length from streams, so video goes straight to the bucket.
    s3: {
      bucket: process.env.SRV_S3__BUCKET,
      region: process.env.SRV_S3__REGION,
      endpoint: process.env.SRV_S3__ENDPOINT,
      accessKey: process.env.SRV_S3__ACCESS_KEY,
      secretKey: process.env.SRV_S3__SECRET_KEY,
    },
  }).next();

// Only when a request comes, as building the app runs this file with none of those settings.
export const GET = (request) => handlers().GET(request);
export const HEAD = (request) => handlers().HEAD(request);
export const POST = (request) => handlers().POST(request);
export const PUT = (request) => handlers().PUT(request);
export const DELETE = (request) => handlers().DELETE(request);
