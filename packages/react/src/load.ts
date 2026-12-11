// Fetching feeds and what goes with them. Feeds come from anywhere, so a host that hangs or sends
// far too much mustn't hold a page up.
import { FeedError, parseFeed, type Feed } from './parse.js';
import { parseResolutions } from './qualities.js';
import { isWebUrl } from './url.js';

const TIMEOUT_MS = 15_000;
const MAX_FEED_BYTES = 16 * 1024 * 1024;
const MAX_SMALL_BYTES = 64 * 1024;
/** How long a page reuses a feed, rather than fetching it again for each component. */
const FRESH_MS = 60_000;

/** Why something couldn't be loaded. */
export type LoadProblem = 'members-only' | 'not-found' | 'error';

export class LoadError extends Error {
  constructor(readonly problem: LoadProblem, message: string) {
    super(message);
    this.name = 'LoadError';
  }
}

export interface FetchOptions {
  /** Passed to `fetch`, such as Next.js's `{ next: { revalidate: 60 } }`. */
  init?: RequestInit;
  /** Instead of the global one. */
  fetch?: typeof globalThis.fetch;
}

async function fetchText(url: string, maxBytes: number, { init, fetch = globalThis.fetch }: FetchOptions = {}): Promise<string> {
  if (!isWebUrl(url)) throw new LoadError('error', `Not a web address: ${url}`);
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), TIMEOUT_MS);
  try {
    const response = await fetch(url, { ...init, signal: init?.signal ? AbortSignal.any([init.signal, abort.signal]) : abort.signal });
    if (response.status === 401 || response.status === 403) throw new LoadError('members-only', 'This is for members');
    if (response.status === 404) throw new LoadError('not-found', `There's nothing at ${url}`);
    if (!response.ok) throw new LoadError('error', `The host answered with ${response.status}`);
    const reader = response.body?.getReader();
    if (!reader) return '';
    const decoder = new TextDecoder();
    let [text, total] = ['', 0];
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return text + decoder.decode();
      total += value.length;
      if (total > maxBytes) throw new LoadError('error', `The answer is larger than ${maxBytes / 1024} KiB`);
      text += decoder.decode(value, { stream: true });
    }
  } catch (e) {
    if (e instanceof LoadError) throw e;
    throw new LoadError('error', abort.signal.aborted ? 'The host took too long to answer' : `Couldn't reach the host: ${(e as Error).message}`);
  } finally {
    clearTimeout(timer);
    // Stops whatever's left of an answer that turned out to be too big.
    abort.abort();
  }
}

/** Fetches a feed, as someone who isn't signed in. Works on a server too. Throws a `LoadError`. */
export async function fetchFeed(url: string, options?: FetchOptions): Promise<Feed> {
  const xml = await fetchText(url, MAX_FEED_BYTES, options);
  try {
    return parseFeed(xml);
  } catch (e) {
    throw new LoadError('error', e instanceof FeedError ? `${url} isn't a srv feed: ${e.message}` : String(e));
  }
}

/** The sizes a video comes in, largest first. */
export const fetchResolutions = async (playlist: string): Promise<[number, number][]> => parseResolutions(await fetchText(playlist, MAX_SMALL_BYTES));

/** A count from a host's answer, or null if that isn't what it sent. */
const count = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null);

export async function fetchViews(url: string): Promise<number | null> {
  return count((JSON.parse(await fetchText(url, MAX_SMALL_BYTES)) as { views?: unknown } | null)?.views);
}

/** Adds a view, returning how many there are now. */
export async function countView(url: string): Promise<number | null> {
  return count((JSON.parse(await fetchText(url, MAX_SMALL_BYTES, { init: { method: 'POST' } })) as { views?: unknown } | null)?.views);
}

export async function fetchLikes(url: string): Promise<number | null> {
  return count((JSON.parse(await fetchText(url, MAX_SMALL_BYTES)) as { likes?: unknown } | null)?.likes);
}

const shared = new Map<string, { at: number; feed: Promise<Feed> }>();

/** Like `fetchFeed`, sharing one copy between everything on the page for a minute. */
export function loadFeed(url: string): Promise<Feed> {
  const have = shared.get(url);
  if (have && Date.now() - have.at < FRESH_MS) return have.feed;
  const feed = fetchFeed(url);
  shareFeed(url, feed);
  // Failing isn't worth remembering: the next try could work.
  feed.catch(() => { if (shared.get(url)?.feed === feed) shared.delete(url); });
  return feed;
}

/** Shares a feed that was loaded some other way, such as on a server. */
export function shareFeed(url: string, feed: Promise<Feed>): void {
  shared.set(url, { at: Date.now(), feed });
}

export function forgetFeed(url: string): void {
  shared.delete(url);
}
