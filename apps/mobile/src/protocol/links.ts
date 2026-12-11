// Links to one video: `<feed URL>#<guid>`. The one form of link to store or share; a stream
// URL can change and can hold someone's access token.
import { isWebUrl } from './url';

export interface VideoRef { feedUrl: string; guid: string }

/** Parses `<feed URL>#<guid>`, or returns null. Splits on the last `#`. */
export function parseVideoRef(link: string): VideoRef | null {
  const trimmed = link.trim();
  const hash = trimmed.lastIndexOf('#');
  if (hash === -1) return null;
  const feedUrl = trimmed.slice(0, hash);
  const guid = trimmed.slice(hash + 1);
  if (!isWebUrl(feedUrl) || guid === '' || /\s/.test(guid)) return null;
  return { feedUrl, guid };
}

export const formatVideoRef = (r: VideoRef): string => `${r.feedUrl}#${r.guid}`;

/** The feed a URL is about: a video link's feed, or the URL itself. */
export const feedUrlOf = (url: string): string => parseVideoRef(url)?.feedUrl ?? url.trim();
