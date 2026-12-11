// Stands in for the example's lib/srv.js, which runs a srv host inside the site. This gets the same feed
// from one somewhere else.
import { LoadError, fetchFeed, type Feed } from '@srv-video/react/feed';

import { DEFAULT_SETTINGS, EXAMPLE_FEED, type SiteSettings } from '../../lib/site.ts';

const settings: SiteSettings = await fetch('/site.json')
  .then(async (r) => ({ ...DEFAULT_SETTINGS, ...(r.ok ? ((await r.json()) as Partial<SiteSettings>) : {}) }))
  .catch(() => DEFAULT_SETTINGS);

export const FEED_URL = `${settings.videos}/feeds/${EXAMPLE_FEED}.xml`;

let loading: Promise<Feed | null> | null = null;

export const getFeed = (): Promise<Feed | null> => (loading ??= fetchFeed(FEED_URL).catch((e: unknown) => {
  if (e instanceof LoadError && e.problem === 'not-found') return null;
  throw e;
}));
