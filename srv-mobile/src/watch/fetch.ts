// Fetching feeds, with a cache of the last good anonymous copy of each. Anything fetched signed
// in holds access tokens, so it's never cached.
import { ApiError, decodeUtf8, errorMessage, fetchLimited, MAX_FEED_BYTES, MAX_PLAYLIST_BYTES, type Fetch } from '../api/http';
import { parseFeed, type Feed } from '../protocol/feed';
import { parseResolutions } from '../protocol/qualities';
import { isWebUrl } from '../protocol/url';

export interface CachedFeed { fetchedAt: number; feed: Feed }

export interface FeedCache {
  get(url: string): Promise<CachedFeed | null>;
  put(url: string, cached: CachedFeed): Promise<void>;
}

export interface WatchDeps {
  fetch: Fetch;
  cache: FeedCache;
  now?: () => number;
}

export const unixNow = (deps: Pick<WatchDeps, 'now'>): number => Math.floor((deps.now?.() ?? Date.now()) / 1000);

/** Fetches a feed anonymously, updating the cache. Members-only feeds fail with 401. */
export async function fetchFeed(url: string, deps: WatchDeps): Promise<Feed> {
  if (!isWebUrl(url)) throw new ApiError(0, `Not a web address: ${url}`);
  const { response, bytes } = await fetchLimited(deps.fetch, url, MAX_FEED_BYTES);
  const body = decodeUtf8(bytes);
  if (response.status === 401) throw new ApiError(401, 'this feed is for members');
  if (response.status === 403) throw new ApiError(403, "this feed isn't available to you");
  if (!response.ok) throw new ApiError(response.status, errorMessage(response.status, body));
  const feed = parseFeed(body);
  // The cache is an optimisation: failing to write it shouldn't fail the fetch.
  await deps.cache.put(url, { fetchedAt: unixNow(deps), feed }).catch(() => undefined);
  return feed;
}

/** The sizes a video's dynamic source offers, largest first. */
export async function fetchResolutions(hlsUrl: string, fetchImpl: Fetch): Promise<[number, number][]> {
  const { response, bytes } = await fetchLimited(fetchImpl, hlsUrl, MAX_PLAYLIST_BYTES);
  if (!response.ok) throw new ApiError(response.status, errorMessage(response.status, ''));
  return parseResolutions(decodeUtf8(bytes));
}
