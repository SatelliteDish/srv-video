// Ported from apps/mobile/src/protocol/url.ts and links.ts. Links to one video are
// `<feed URL>#<guid>`: the one form to share or keep, as a stream's URL can change, and can hold
// someone's access token.

/** An `http://` or `https://` URL with something after the scheme and no spaces. */
export function isWebUrl(url: string): boolean {
  const rest = url.startsWith('https://') ? url.slice(8) : url.startsWith('http://') ? url.slice(7) : null;
  return rest !== null && rest !== '' && !rest.startsWith('/') && !/[\s\\]/.test(rest);
}

/** `url`, if it's safe to load or link to. Feeds can say anything, such as `javascript:`. */
export const webUrl = (url: string | null | undefined): string | undefined => (url && isWebUrl(url) ? url : undefined);

export interface VideoRef {
  feedUrl: string;
  guid: string;
}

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

export const formatVideoRef = (ref: VideoRef): string => `${ref.feedUrl}#${ref.guid}`;

/** A URL on this page's own site can be written as `/video/feeds/cats.xml`. */
export function absoluteUrl(url: string): string {
  if (typeof location === 'undefined' || isWebUrl(url)) return url.trim();
  try {
    return new URL(url.trim(), location.href).href;
  } catch {
    return url;
  }
}

/** Adds to a URL's query, whether or not it has one. */
export const withQuery = (url: string, query: string): string => `${url}${url.includes('?') ? '&' : '?'}${query}`;
