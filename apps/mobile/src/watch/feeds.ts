// The device's wiring for feed fetching: the SQLite cache, and hooks for screens.
import { useQuery } from '@tanstack/react-query';

import { appFetch, clientFor, withHttpConfirm } from '../api/clients';
import { ApiError } from '../api/http';
import { useAccounts } from '../accounts/store';
import { db } from '../db';
import type { Feed } from '../protocol/feed';
import { fetchFeed, type CachedFeed, type FeedCache, type WatchDeps } from './fetch';
import { loadFeed, type LoadedFeed } from './loadFeed';
import type { FeedProvider } from './recommend';
import { useFollows } from './follows';

export const feedCache: FeedCache = {
  async get(url): Promise<CachedFeed | null> {
    const row = await db().getFirstAsync<{ fetched_at: number; feed: string }>('SELECT fetched_at, feed FROM feed_cache WHERE url = ?', url);
    return row ? { fetchedAt: row.fetched_at, feed: JSON.parse(row.feed) as Feed } : null;
  },
  async put(url, cached) {
    await db().runAsync(
      'INSERT INTO feed_cache (url, fetched_at, feed) VALUES (?, ?, ?) ON CONFLICT (url) DO UPDATE SET fetched_at = excluded.fetched_at, feed = excluded.feed',
      url, cached.fetchedAt, JSON.stringify(cached.feed),
    );
  },
};

export const watchDeps: WatchDeps = { fetch: appFetch, cache: feedCache };

/** For recommendations: anonymous, so feeds with tokens never reach the cache. */
export const feedProvider: FeedProvider = {
  cached: (url) => feedCache.get(url),
  fetch: (url) => fetchFeed(url, watchDeps),
  nowSecs: () => Math.floor(Date.now() / 1000),
  isAuthError: (e) => e instanceof ApiError && (e.kind === 'unauthorized' || e.kind === 'forbidden'),
};

/** Loads a feed as the active account. Tokens in it stay in memory, for this session only. */
export function loadFeedAsActive(url: string): Promise<LoadedFeed> {
  const account = useAccounts.getState().account;
  return withHttpConfirm(async () => {
    const loaded = await loadFeed(url, account ? () => clientFor(url, account) : null, watchDeps);
    useFollows.getState().refresh(url, loaded.feed);
    return loaded;
  });
}

export function useFeed(url: string | null) {
  const fingerprint = useAccounts((s) => s.active?.fingerprint ?? null);
  return useQuery({
    queryKey: ['feed', url, fingerprint],
    queryFn: () => loadFeedAsActive(url!),
    enabled: url !== null,
    retry: false,
    staleTime: 60_000,
  });
}
