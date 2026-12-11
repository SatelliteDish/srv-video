// The host, and what this site reads from it. Only for server code.
import { sharedSrv } from '@srv-video/node';
import { fetchFeed, LoadError } from '@srv-video/react/feed';
import { cache } from 'react';

const { env } = process;

/** Where viewers reach srv. The path has to be where its route is, which is app/video. */
const PUBLIC_URL = env.SRV_PUBLIC_URL || 'http://127.0.0.1:3000/video';

/** The feed this site is about, which examples/seed.sh creates. */
export const FEED_URL = `${PUBLIC_URL}/feeds/patterns.xml`;

/** Made when it's first needed, rather than when this file loads, as building the site loads it too. */
export const srv = () =>
  sharedSrv({
    publicUrl: PUBLIC_URL,
    dataDir: env.SRV_DATA_DIR || 'srv-data',
    // Fingerprints of accounts that can manage it from the srv apps. `srv-host account` shows yours.
    admins: JSON.parse(env.SRV_ADMINS || '[]'),
    transcoding: env.SRV_TRANSCODE__ENABLED !== 'false',
    // Use this for a real site. Next.js strips Content-Length from what it streams, so this sends
    // viewers straight to the bucket for video instead.
    s3: env.SRV_S3__BUCKET
      ? {
          bucket: env.SRV_S3__BUCKET,
          region: env.SRV_S3__REGION,
          endpoint: env.SRV_S3__ENDPOINT,
          accessKey: env.SRV_S3__ACCESS_KEY,
          secretKey: env.SRV_S3__SECRET_KEY,
        }
      : undefined,
  });

/**
 * The feed, or null if it isn't there. Asks the host in this process, rather than over the network,
 * and only once for each page however many components want it.
 */
export const getFeed = cache(async () => {
  try {
    return await fetchFeed(FEED_URL, { fetch: (url, init) => srv().fetch(new Request(url, init)) });
  } catch (e) {
    if (e instanceof LoadError && e.problem === 'not-found') return null;
    throw e;
  }
});
