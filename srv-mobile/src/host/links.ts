// Checks a link before it's added to a related list, by fetching it: only srv feeds and videos
// count, since viewers' recommendations follow these links. Port of the desktop's links.rs.
import { ApiError } from '../api/http';
import { FeedError, findVideo } from '../protocol/feed';
import { feedUrlOf, formatVideoRef, parseVideoRef } from '../protocol/links';
import { withScheme } from '../protocol/url';
import { fetchFeed, type WatchDeps } from '../watch/fetch';

export const MAX_RELATED = 50;
export type LinkKind = 'feeds' | 'videos';

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The link, normalized, or throws saying what's wrong. */
export async function checkLink(kind: LinkKind, input: string, deps: WatchDeps): Promise<string> {
  // Private feeds are still srv feeds; only their members will see them suggested.
  const isPrivate = (e: unknown) => e instanceof ApiError && e.kind === 'unauthorized';
  if (kind === 'feeds') {
    const url = feedUrlOf(withScheme(input));
    try {
      await fetchFeed(url, deps);
      return url;
    } catch (e) {
      if (isPrivate(e)) return url;
      throw new Error(e instanceof FeedError ? `${url} isn't an srv feed` : `Couldn't check ${url}: ${message(e)}`);
    }
  }
  const link = parseVideoRef(withScheme(input));
  if (!link) throw new Error('That isn\'t an srv video link. Use "Copy srv link" on a video: its feed URL, #, then the video\'s id.');
  try {
    const feed = await fetchFeed(link.feedUrl, deps);
    if (!findVideo(feed, link.guid)) throw new Error(`${link.feedUrl} has no video "${link.guid}"`);
    return formatVideoRef(link);
  } catch (e) {
    if (isPrivate(e)) return formatVideoRef(link);
    if (e instanceof FeedError) throw new Error(`${link.feedUrl} isn't an srv feed`);
    if (e instanceof ApiError) throw new Error(`Couldn't check ${link.feedUrl}: ${e.message}`);
    throw e;
  }
}
