// Loading a feed as a particular account, so members-only feeds work. Port of
// srv-core/src/watch/load.rs: what a host serves depends on who asks.
import { ApiClient } from '../api/client';
import { ApiError } from '../api/http';
import { hasAccessTokens, parseFeed, type Feed } from '../protocol/feed';
import { fetchFeed, type WatchDeps } from './fetch';

export type LoadedFeed = { feed: Feed; member: boolean };

export class LoadError extends Error {
  constructor(readonly reason: 'sign-in' | 'not-listed' | 'other', message: string) { super(message); }
}

const isAuth = (e: unknown) => e instanceof ApiError && (e.kind === 'unauthorized' || e.kind === 'forbidden');

/**
 * Loads a feed. Members-only feeds are fetched again signed in if there's an account, so the
 * host can include its access tokens. `client` builds the client lazily because it can refuse
 * (plain HTTP): that error is passed on rather than treated as "not a member".
 */
export async function loadFeed(url: string, client: (() => ApiClient) | null, deps: WatchDeps): Promise<LoadedFeed> {
  const signedIn = async (make: () => ApiClient) => parseFeed(await make().fetchFeedXml(url));
  let anonymous: Feed;
  try {
    anonymous = await fetchFeed(url, deps);
  } catch (e) {
    if (e instanceof ApiError && e.kind === 'unauthorized') {
      if (!client) throw new LoadError('sign-in', 'This feed is private: it needs an account on its list.');
      try {
        return { feed: await signedIn(client), member: true };
      } catch (inner) {
        if (inner instanceof ApiError && inner.kind === 'forbidden') {
          throw new LoadError('not-listed', "This feed is private, and this account isn't on its list.");
        }
        throw inner;
      }
    }
    throw e;
  }
  if (anonymous.access === 'public' || !client) return { feed: anonymous, member: false };
  // A teaser: public, but only members get video links that work.
  try {
    const feed = await signedIn(client);
    return { feed, member: hasAccessTokens(feed) || feed.videos.length === 0 };
  } catch (e) {
    if (isAuth(e)) return { feed: anonymous, member: false };
    throw e;
  }
}
